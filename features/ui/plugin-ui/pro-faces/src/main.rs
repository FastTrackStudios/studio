//! `cargo run -p pro-faces -- [<library folder>]`: write every effect's Pro
//! package into the library (default: `face-library`'s factory folder),
//! as `<effect>/pro/`.

fn main() {
    let folder = std::env::args().nth(1).map_or_else(
        || std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../face-library/factory")),
        std::path::PathBuf::from,
    );
    for pro in pro_faces::all() {
        let at = folder.join(pro.effect).join("pro");
        if let Err(why) = pro_faces::write(&pro, &at) {
            eprintln!("{}: {why}", pro.effect);
            std::process::exit(1);
        }
        println!("wrote {} ({} controls) to {}", pro.name, pro.controls.len(), at.display());
    }
    let faces = plugin_faces::all();
    for hardware in pro_faces::hardware::HARDWARE {
        let at = folder.join(hardware.effect).join(hardware.name);
        if let Err(why) = pro_faces::hardware::write(hardware, &faces, &at) {
            eprintln!("{}: {why}", hardware.name);
            std::process::exit(1);
        }
        println!("wrote the {} face to {}", hardware.title, at.display());
    }
}
