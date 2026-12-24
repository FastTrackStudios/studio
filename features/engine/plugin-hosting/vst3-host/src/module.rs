//! A VST3 module: a bundle's library, loaded, entered and asked for its
//! factory; the classes the factory makes; where bundles are.

use std::{
    ffi::{c_char, c_void},
    path::{Path, PathBuf},
};

use vst3::{
    ComPtr,
    Steinberg::{
        IPluginFactory, IPluginFactory2, IPluginFactory2Trait, IPluginFactoryTrait, PClassInfo, PClassInfo2, PFactoryInfo, TUID, kResultOk,
    },
};

use crate::reload_copy::Copied;

/// Bundles are looked for this deep under each folder (vendors nest them).
const DEPTH: usize = 3;

/// Every `.vst3` under `folders`, sorted, a bundle's own insides skipped.
pub fn bundles_in(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for folder in folders {
        walk(folder, DEPTH, &mut found);
    }
    found
}

fn walk(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("vst3")) {
            if !found.contains(&path) {
                found.push(path);
            }
        } else if depth > 0 && std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) {
            walk(&path, depth - 1, found);
        }
    }
}

/// The library inside `bundle`, where VST3's module layout puts it on this
/// platform; a `.vst3` that's a file is its own library (the old layout).
pub fn library_of(bundle: &Path) -> PathBuf {
    if bundle.is_file() {
        return bundle.to_path_buf();
    }
    let stem = bundle
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let contents = bundle.join("Contents");
    if cfg!(target_os = "macos") {
        mac_library(bundle)
    } else if cfg!(target_os = "windows") {
        contents.join("x86_64-win").join(format!("{stem}.vst3"))
    } else {
        contents
            .join(format!("{}-linux", std::env::consts::ARCH))
            .join(format!("{stem}.so"))
    }
}

/// A macOS bundle's library: `Contents/MacOS/` and the executable its
/// `Info.plist` names (`CFBundleExecutable`), else the bundle's own name.
/// A bundle may name it otherwise: every iZotope Ozone 12 bundle's is
/// `PluginHooksVST3`, and none of them opened by its own name.
pub(crate) fn mac_library(bundle: &Path) -> PathBuf {
    let contents = bundle.join("Contents");
    let named = plist::Value::from_file(contents.join("Info.plist"))
        .ok()
        .and_then(|info| info.as_dictionary()?.get("CFBundleExecutable")?.as_string().map(str::to_owned))
        .filter(|name| !name.is_empty() && !name.contains('/'));
    let stem = || {
        bundle
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    contents.join("MacOS").join(named.unwrap_or_else(stem))
}

/// One class a factory makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Class {
    pub id: TUID,
    pub name: String,
    /// "Audio Module Class" for a plug-in's component.
    pub category: String,
    /// `|`-separated: "Fx|EQ", "Instrument|Synth".
    pub subcategories: String,
    pub vendor: String,
    pub version: String,
}

impl Class {
    /// A plug-in (its component), not a controller or anything else.
    pub fn is_plugin(&self) -> bool {
        self.category == "Audio Module Class"
    }

    pub fn is_instrument(&self) -> bool {
        self.subcategories.split('|').any(|sub| sub.eq_ignore_ascii_case("Instrument"))
    }
}

/// Text from a fixed C array, up to its first zero.
pub(crate) fn text(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars.iter().take_while(|byte| **byte != 0).map(|byte| *byte as u8).collect();
    String::from_utf8_lossy(&bytes).trim().to_string()
}

type Entry = unsafe extern "system" fn(*mut c_void) -> bool;
type Exit = unsafe extern "system" fn() -> bool;
type GetFactory = unsafe extern "system" fn() -> *mut IPluginFactory;

/// A loaded module. Dropping it lets the factory go and leaves the module
/// (its exit is called); the library itself is unloaded last.
pub struct Module {
    factory: Option<ComPtr<IPluginFactory>>,
    library: libloading::Library,
    pub bundle: PathBuf,
    /// The bundle as `BundleEntry` was given it (macOS), kept, never read.
    #[cfg(target_os = "macos")]
    _cf_bundle: Option<objc2_core_foundation::CFRetained<objc2_core_foundation::CFBundle>>,
    /// The copy it was loaded from after a reload, removed once the library
    /// is unloaded (the last field: dropped last).
    _copy: Option<Copied>,
}

impl Module {
    /// Load `bundle`'s library, enter it and take its factory.
    ///
    /// # Errors
    ///
    /// Why it wouldn't load, in words.
    pub fn load(bundle: &Path) -> Result<Module, String> {
        let path = library_of(bundle);
        // SAFETY: loading a plug-in's library runs its initialisers: that is
        // what hosting it means. A crash in them is the reason scans and
        // sandboxed instances run in a child process.
        let library = unsafe { libloading::Library::new(&path) }.map_err(|why| format!("{}: {why}", path.display()))?;
        // macOS's entry takes the bundle as CoreFoundation's, kept while
        // the module is (until after its exit).
        #[cfg(target_os = "macos")]
        let cf_bundle = objc2_core_foundation::CFURL::from_directory_path(bundle)
            .and_then(|url| objc2_core_foundation::CFBundle::new(None, Some(&url)));
        #[cfg(target_os = "macos")]
        let argument = cf_bundle
            .as_deref()
            .map_or(std::ptr::null_mut(), |cf| std::ptr::from_ref(cf).cast_mut().cast::<c_void>());
        #[cfg(not(target_os = "macos"))]
        let argument = std::ptr::null_mut();
        enter(&library, argument)?;
        // SAFETY: `GetPluginFactory` is VST3's one required export, with
        // this signature.
        let get: libloading::Symbol<'_, GetFactory> = unsafe { library.get(b"GetPluginFactory\0") }.map_err(|why| why.to_string())?;
        // SAFETY: the export takes nothing and gives a factory it owns one
        // reference of, or null.
        let factory = unsafe { ComPtr::from_raw(get()) }.ok_or("its factory is null")?;
        Ok(Module {
            factory: Some(factory),
            library,
            bundle: bundle.to_path_buf(),
            #[cfg(target_os = "macos")]
            _cf_bundle: cf_bundle,
            _copy: None,
        })
    }

    /// Load a rebuilt bundle from its copy, kept while the module is.
    pub(crate) fn load_copy(copied: Copied) -> Result<Module, String> {
        let mut module = Module::load(copied.bundle())?;
        module._copy = Some(copied);
        Ok(module)
    }

    pub fn factory(&self) -> &ComPtr<IPluginFactory> {
        self.factory.as_ref().expect("the factory lives as long as the module")
    }

    /// The vendor the factory names, for classes that don't.
    pub fn vendor(&self) -> String {
        // SAFETY: a zeroed `PFactoryInfo` is valid (plain arrays and ints).
        let mut info: PFactoryInfo = unsafe { std::mem::zeroed() };
        // SAFETY: a live factory writing into our struct.
        if unsafe { self.factory().getFactoryInfo(&mut info) } == kResultOk {
            text(&info.vendor)
        } else {
            String::new()
        }
    }

    /// Every class the factory makes, with its version 2 details where it
    /// has them.
    pub fn classes(&self) -> Vec<Class> {
        let factory = self.factory();
        let second = factory.cast::<IPluginFactory2>();
        let vendor = self.vendor();
        // SAFETY: a live factory.
        let count = unsafe { factory.countClasses() };
        (0..count)
            .filter_map(|index| class(factory, second.as_ref(), index, &vendor))
            .collect()
    }
}

fn class(factory: &ComPtr<IPluginFactory>, second: Option<&ComPtr<IPluginFactory2>>, index: i32, vendor: &str) -> Option<Class> {
    if let Some(second) = second {
        // SAFETY: zeroed is a valid `PClassInfo2` (plain arrays and ints).
        let mut info: PClassInfo2 = unsafe { std::mem::zeroed() };
        // SAFETY: a live factory filling our struct; `index` is below its count.
        if unsafe { second.getClassInfo2(index, &mut info) } == kResultOk {
            let own = text(&info.vendor);
            return Some(Class {
                id: info.cid,
                name: text(&info.name),
                category: text(&info.category),
                subcategories: text(&info.subCategories),
                vendor: if own.is_empty() { vendor.to_string() } else { own },
                version: text(&info.version),
            });
        }
    }
    // SAFETY: zeroed is a valid `PClassInfo` (plain arrays and ints).
    let mut info: PClassInfo = unsafe { std::mem::zeroed() };
    // SAFETY: a live factory filling our struct; `index` is below its count.
    (unsafe { factory.getClassInfo(index, &mut info) } == kResultOk).then(|| Class {
        id: info.cid,
        name: text(&info.name),
        category: text(&info.category),
        subcategories: String::new(),
        vendor: vendor.to_string(),
        version: String::new(),
    })
}

/// The names macOS's module entry and exit go by: the VST3 SDK's
/// (`bundleEntry`, `bundleExit`, what every plug-in built with it exports),
/// then the capitalised spelling some older ones used. Only `BundleEntry`
/// was looked for until 2026-12, so no plug-in on macOS was ever entered:
/// most coped, but FabFilter's Pro-L 2 learns its own path there, and
/// without it looked for its resources in the host's folder and aborted
/// ("Resource 'transparent.limiter' not found").
const MACOS_ENTRY: [&[u8]; 2] = [b"bundleEntry\0", b"BundleEntry\0"];
const MACOS_EXIT: [&[u8]; 2] = [b"bundleExit\0", b"BundleExit\0"];

/// The first of `names` the library exports.
fn export<'l, T>(library: &'l libloading::Library, names: &[&'static [u8]]) -> Option<(libloading::Symbol<'l, T>, &'static str)> {
    names.iter().find_map(|name| {
        // SAFETY: the caller names exports whose signature is `T`.
        let symbol = unsafe { library.get::<T>(name) }.ok()?;
        Some((symbol, std::str::from_utf8(&name[..name.len() - 1]).unwrap_or("its entry")))
    })
}

/// The platform's module entry, if the library has one, given `argument`
/// (macOS's `bundleEntry`: the bundle's `CFBundleRef`; Linux's
/// `ModuleEntry`: nothing).
fn enter(library: &libloading::Library, argument: *mut c_void) -> Result<(), String> {
    let name: &'static [u8] = if cfg!(target_os = "windows") {
        b"InitDll\0"
    } else {
        b"ModuleEntry\0"
    };
    if cfg!(target_os = "windows") {
        // SAFETY: `InitDll` takes nothing; called through the same pointer
        // type with an ignored argument would be wrong, so it's typed apart.
        let init: Result<libloading::Symbol<'_, Exit>, _> = unsafe { library.get(name) };
        return match init {
            // SAFETY: the export's signature, as VST3 defines it.
            Ok(init) if !unsafe { init() } => Err("InitDll refused".into()),
            _ => Ok(()),
        };
    }
    let names: &[&'static [u8]] = if cfg!(target_os = "macos") { &MACOS_ENTRY } else { &[name] };
    match export::<Entry>(library, names) {
        // SAFETY: the entry export's signature, as VST3 defines it, called
        // once, before the factory is asked for.
        Some((entry, name)) if !unsafe { entry(argument) } => Err(format!("{name} refused")),
        _ => Ok(()),
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        // The factory goes before the module is left.
        self.factory = None;
        let name: &'static [u8] = if cfg!(target_os = "windows") {
            b"ExitDll\0"
        } else {
            b"ModuleExit\0"
        };
        let names: &[&'static [u8]] = if cfg!(target_os = "macos") { &MACOS_EXIT } else { &[name] };
        // The exit export's signature, called once, after every object the
        // module made is gone (the host drops instances first).
        if let Some((exit, _)) = export::<Exit>(&self.library, names) {
            // SAFETY: as above.
            let _ = unsafe { exit() };
        }
    }
}
