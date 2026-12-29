//! What a VST3 host must give its plug-ins: the host application (its
//! name, and the messages and attribute lists it makes for a plug-in's two
//! halves to talk through), a component handler (the controller's own
//! edits and restarts), and a stream (state in and out). And a class id as
//! text, both ways.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::{CStr, CString, c_void},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use parameters::{Normalized, ParameterId};
use plugin_host::ParameterChange;
use vst3::{
    Class, ComWrapper, Interface,
    Steinberg::{
        FIDString, IBStream,
        IBStream_::IStreamSeekMode_,
        IBStreamTrait, TBool, TUID,
        Vst::{
            IAttributeList, IAttributeList_::AttrID, IAttributeListTrait, IComponentHandler, IComponentHandler2, IComponentHandler2Trait,
            IComponentHandlerTrait, IHostApplication, IHostApplicationTrait, IMessage, IMessageTrait, ParamID, ParamValue, RestartFlags_,
            String128, TChar,
        },
        int32, int64, kInvalidArgument, kNoInterface, kNotImplemented, kResultFalse, kResultOk, tresult, uint32,
    },
};

/// A class id as written after `vst3:`: its four words in hex, in the
/// order `uid(a, b, c, d)` gives them (the bytes differ on Windows).
pub fn class_id_text(id: &TUID) -> String {
    let bytes: [u8; 16] = id.map(|byte| byte as u8);
    let words: [u32; 4] = if cfg!(target_os = "windows") {
        let half = |at: usize| u32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
        [
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            (half(4) << 16) | half(6),
            u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            u32::from_be_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
        ]
    } else {
        [0, 4, 8, 12].map(|at| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]))
    };
    words.iter().map(|word| format!("{word:08X}")).collect()
}

/// The class id `text` names, if it's 32 hex digits.
pub fn class_id_of(text: &str) -> Option<TUID> {
    let text = text.trim();
    if text.len() != 32 || !text.is_ascii() {
        return None;
    }
    let word = |at: usize| u32::from_str_radix(&text[at..at + 8], 16).ok();
    Some(vst3::uid(word(0)?, word(8)?, word(16)?, word(24)?))
}

/// The host, as a plug-in asks for it.
pub struct HostApplication;

impl Class for HostApplication {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApplication {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        // SAFETY: the plug-in's out-parameter, 128 characters.
        let name = unsafe { &mut *name };
        for (to, from) in name.iter_mut().zip("Studio".encode_utf16().chain([0])) {
            *to = from as _;
        }
        kResultOk
    }

    unsafe fn createInstance(&self, class: *mut TUID, interface: *mut TUID, made: *mut *mut c_void) -> tresult {
        if made.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the plug-in's out-parameter.
        unsafe { *made = std::ptr::null_mut() };
        // SAFETY: the plug-in's two ids, 16 bytes each, when given.
        let (Some(class), Some(interface)) = (unsafe { class.as_ref() }, unsafe { interface.as_ref() }) else {
            return kInvalidArgument;
        };
        // The class asked for is the interface it's asked as (the SDK's
        // hosts take either).
        let is = |id: &TUID, iid: &[u8; 16]| id.map(|byte| byte as u8) == *iid;
        let wanted = |iid: &[u8; 16]| is(class, iid) || is(interface, iid);
        let object = if wanted(&IMessage::IID) {
            ComWrapper::new(Message::default())
                .to_com_ptr::<IMessage>()
                .map(|message| message.into_raw().cast::<c_void>())
        } else if wanted(&IAttributeList::IID) {
            ComWrapper::new(Attributes::default())
                .to_com_ptr::<IAttributeList>()
                .map(|list| list.into_raw().cast::<c_void>())
        } else {
            None
        };
        match object {
            Some(object) => {
                // SAFETY: the plug-in's out-parameter; the reference made is the plug-in's.
                unsafe { *made = object };
                kResultOk
            }
            None => kNoInterface,
        }
    }
}

/// A message one half of a plug-in sends the other (`IConnectionPoint::notify`):
/// its id and its attributes.
pub struct Message {
    id: RefCell<Option<CString>>,
    attributes: ComWrapper<Attributes>,
}

impl Default for Message {
    fn default() -> Message {
        Message {
            id: RefCell::new(None),
            attributes: ComWrapper::new(Attributes::default()),
        }
    }
}

impl Class for Message {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for Message {
    unsafe fn getMessageID(&self) -> FIDString {
        self.id.borrow().as_ref().map_or(std::ptr::null(), |id| id.as_ptr())
    }

    unsafe fn setMessageID(&self, id: FIDString) {
        // SAFETY: the plug-in's zero-ended id, when given; copied.
        *self.id.borrow_mut() = (!id.is_null()).then(|| unsafe { CStr::from_ptr(id) }.to_owned());
    }

    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        // Not a new reference: the message keeps it (the SDK's `getAttributes`).
        self.attributes
            .as_com_ref::<IAttributeList>()
            .map_or(std::ptr::null_mut(), |list| list.as_ptr())
    }
}

/// One attribute's value.
#[derive(Debug, Clone, PartialEq)]
enum Attribute {
    Int(i64),
    Float(f64),
    /// UTF-16, without its ending zero.
    Text(Vec<TChar>),
    Bytes(Vec<u8>),
}

/// Values by name, as a message carries them.
#[derive(Default)]
pub struct Attributes(RefCell<BTreeMap<CString, Attribute>>);

impl Class for Attributes {
    type Interfaces = (IAttributeList,);
}

impl Attributes {
    fn set(&self, id: AttrID, value: Attribute) -> tresult {
        if id.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the plug-in's zero-ended name; copied.
        let name = unsafe { CStr::from_ptr(id) }.to_owned();
        self.0.borrow_mut().insert(name, value);
        kResultOk
    }

    fn get(&self, id: AttrID) -> Option<Attribute> {
        // SAFETY: the plug-in's zero-ended name, when given.
        (!id.is_null())
            .then(|| unsafe { CStr::from_ptr(id) })
            .and_then(|name| self.0.borrow().get(name).cloned())
    }
}

impl IAttributeListTrait for Attributes {
    unsafe fn setInt(&self, id: AttrID, value: int64) -> tresult {
        self.set(id, Attribute::Int(value))
    }

    unsafe fn getInt(&self, id: AttrID, value: *mut int64) -> tresult {
        match (self.get(id), value.is_null()) {
            (Some(Attribute::Int(int)), false) => {
                // SAFETY: the plug-in's out-parameter.
                unsafe { *value = int };
                kResultOk
            }
            _ => kResultFalse,
        }
    }

    unsafe fn setFloat(&self, id: AttrID, value: f64) -> tresult {
        self.set(id, Attribute::Float(value))
    }

    unsafe fn getFloat(&self, id: AttrID, value: *mut f64) -> tresult {
        match (self.get(id), value.is_null()) {
            (Some(Attribute::Float(float)), false) => {
                // SAFETY: the plug-in's out-parameter.
                unsafe { *value = float };
                kResultOk
            }
            _ => kResultFalse,
        }
    }

    unsafe fn setString(&self, id: AttrID, string: *const TChar) -> tresult {
        if string.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the plug-in's zero-ended UTF-16 string: read up to its zero.
        let length = (0..).take_while(|at| unsafe { *string.add(*at) } != 0).count();
        // SAFETY: `length` characters before the zero, as counted.
        let text = unsafe { std::slice::from_raw_parts(string, length) }.to_vec();
        self.set(id, Attribute::Text(text))
    }

    unsafe fn getString(&self, id: AttrID, string: *mut TChar, size_in_bytes: uint32) -> tresult {
        let Some(Attribute::Text(text)) = self.get(id) else {
            return kResultFalse;
        };
        let room = size_in_bytes as usize / std::mem::size_of::<TChar>();
        if string.is_null() || room == 0 {
            return kInvalidArgument;
        }
        // As much as fits, and the ending zero.
        let count = text.len().min(room - 1);
        // SAFETY: the plug-in's buffer holds `room` characters; `count + 1` is no more.
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr(), string, count);
            *string.add(count) = 0;
        }
        kResultOk
    }

    unsafe fn setBinary(&self, id: AttrID, data: *const c_void, size_in_bytes: uint32) -> tresult {
        let bytes = if size_in_bytes == 0 || data.is_null() {
            Vec::new()
        } else {
            // SAFETY: the plug-in's `size_in_bytes` bytes; copied.
            unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size_in_bytes as usize) }.to_vec()
        };
        self.set(id, Attribute::Bytes(bytes))
    }

    unsafe fn getBinary(&self, id: AttrID, data: *mut *const c_void, size_in_bytes: *mut uint32) -> tresult {
        if data.is_null() || size_in_bytes.is_null() || id.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the plug-in's zero-ended name.
        let name = unsafe { CStr::from_ptr(id) };
        let held = self.0.borrow();
        let Some(Attribute::Bytes(bytes)) = held.get(name) else {
            return kResultFalse;
        };
        // The bytes stay where the list keeps them until it's changed or
        // let go of (the SDK's `getBinary`): a pointer into them.
        // SAFETY: the plug-in's out-parameters.
        unsafe {
            *data = bytes.as_ptr().cast();
            *size_in_bytes = bytes.len() as uint32;
        }
        kResultOk
    }
}

/// One pending value per parameter. A long drag while stopped still leaves
/// room for the last turn. Only the control side takes the lock in Told.
#[derive(Default)]
pub(crate) struct Values {
    dirty: AtomicBool,
    slots: Vec<(ParamID, AtomicU64)>,
}

const EMPTY: u64 = u64::MAX;

impl Values {
    fn put(&self, id: ParamID, value: f64) {
        if let Some((_, slot)) = self.slots.iter().find(|(key, _)| *key == id) {
            slot.store(value.to_bits(), Ordering::Release);
            self.dirty.store(true, Ordering::Release);
        }
    }

    /// Acknowledge only points accepted by a successful process call.
    pub fn take<const N: usize>(&self, batch: &mut [(usize, u64); N]) -> usize {
        if !self.dirty.swap(false, Ordering::Acquire) {
            return 0;
        }
        let mut count = 0;
        for (index, (_, slot)) in self.slots.iter().enumerate() {
            let bits = slot.load(Ordering::Acquire);
            if bits != EMPTY {
                if count == N {
                    self.dirty.store(true, Ordering::Release);
                    break;
                }
                batch[count] = (index, bits);
                count += 1;
            }
        }
        count
    }

    pub fn id(&self, index: usize) -> ParamID {
        self.slots[index].0
    }

    pub fn finish(&self, batch: &[(usize, u64)], ok: bool) {
        if !ok {
            self.dirty.store(true, Ordering::Release);
            return;
        }
        for &(index, bits) in batch {
            // A newer turn during process must survive for the next block.
            let _ = self.slots[index]
                .1
                .compare_exchange(bits, EMPTY, Ordering::AcqRel, Ordering::Relaxed);
        }
    }
}

#[derive(Default)]
struct Delivery {
    sound: Arc<Values>,
    edits: BTreeMap<ParamID, f64>,
}

impl Delivery {
    fn pending(&self) -> Vec<(ParamID, f64)> {
        self.edits
            .iter()
            .filter_map(|(&id, &value)| {
                let slot = self.sound.slots.iter().find(|(key, _)| *key == id);
                slot.is_none_or(|(_, v)| v.load(Ordering::Acquire) != EMPTY).then_some((id, value))
            })
            .collect()
    }
}

/// What the controller tells the host: its own edits (a person at its
/// editor), and that it must be restarted or its latency changed.
#[derive(Default)]
pub struct Told {
    delivery: Mutex<Delivery>,
    pub changes: Mutex<Vec<ParameterChange>>,
    pub latency_changed: AtomicBool,
    /// The host is giving it a state or a value: that its values changed is
    /// no news.
    giving: AtomicBool,
}

impl Told {
    pub fn set(&self, id: ParamID, value: f64, editor: bool) {
        let mut delivery = self.delivery.lock().unwrap_or_else(PoisonError::into_inner);
        if editor {
            delivery.edits.insert(id, value);
        } else {
            delivery.edits.remove(&id);
        }
        delivery.sound.put(id, value);
    }

    pub fn pending(&self) -> Vec<(ParamID, f64)> {
        self.delivery.lock().unwrap_or_else(PoisonError::into_inner).pending()
    }

    pub(crate) fn replace(&self, initial: Vec<(ParamID, f64)>) -> Arc<Values> {
        let mut delivery = self.delivery.lock().unwrap_or_else(PoisonError::into_inner);
        delivery.edits = delivery.pending().into_iter().collect();
        delivery.sound = Arc::new(Values {
            slots: initial
                .into_iter()
                .map(|(id, value)| (id, AtomicU64::new(delivery.edits.get(&id).copied().unwrap_or(value).to_bits())))
                .collect(),
            dirty: AtomicBool::new(true),
        });
        Arc::clone(&delivery.sound)
    }

    pub fn restore(&self, initial: Vec<(ParamID, f64)>, edits: Vec<(ParamID, f64)>) {
        let mut delivery = self.delivery.lock().unwrap_or_else(PoisonError::into_inner);
        delivery.edits = edits.into_iter().collect();
        for (id, value) in initial {
            delivery.sound.put(id, value);
        }
    }

    /// `give` the plug-in a state or a value, nothing it says of having
    /// changed with it taken for a person's doing.
    pub fn while_giving<R>(&self, give: impl FnOnce() -> R) -> R {
        self.giving.store(true, Ordering::Release);
        let given = give();
        self.giving.store(false, Ordering::Release);
        given
    }

    /// Something other than one parameter changed: its state is worth
    /// keeping again. Said once until it's asked for.
    pub fn state_changed(&self) {
        let mut changes = self.changes.lock().unwrap_or_else(PoisonError::into_inner);
        if changes.last() != Some(&ParameterChange::State) {
            changes.push(ParameterChange::State);
        }
    }

    /// [`state_changed`](Self::state_changed), as the plug-in says it.
    fn says_changed(&self) {
        if !self.giving.load(Ordering::Acquire) {
            self.state_changed();
        }
    }
}

/// The component handler, telling [`Told`].
pub struct ComponentHandler(pub Arc<Told>);

impl Class for ComponentHandler {
    type Interfaces = (IComponentHandler, IComponentHandler2);
}

impl ComponentHandler {
    fn tell(&self, change: ParameterChange) -> tresult {
        self.0.changes.lock().unwrap_or_else(PoisonError::into_inner).push(change);
        kResultOk
    }
}

impl IComponentHandlerTrait for ComponentHandler {
    unsafe fn beginEdit(&self, id: ParamID) -> tresult {
        self.tell(ParameterChange::Begin {
            parameter: ParameterId::Number(id),
        })
    }

    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        if self.0.giving.load(Ordering::Acquire) {
            return kResultOk;
        }
        self.0.set(id, Normalized::new(value).get(), true);
        self.tell(ParameterChange::Value {
            parameter: ParameterId::Number(id),
            value: Normalized::new(value),
        })
    }

    unsafe fn endEdit(&self, id: ParamID) -> tresult {
        self.tell(ParameterChange::End {
            parameter: ParameterId::Number(id),
        })
    }

    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        if flags & RestartFlags_::kLatencyChanged as int32 != 0 {
            self.0.latency_changed.store(true, Ordering::Release);
        }
        // A preset chosen in its window: many values at once, none told.
        if flags & RestartFlags_::kParamValuesChanged as int32 != 0 {
            self.0.says_changed();
        }
        kResultOk
    }
}

impl IComponentHandler2Trait for ComponentHandler {
    /// What it keeps changed, maybe none of its parameters (a sample chosen).
    unsafe fn setDirty(&self, state: TBool) -> tresult {
        if state != 0 {
            self.0.says_changed();
        }
        kResultOk
    }

    unsafe fn requestOpenEditor(&self, _: FIDString) -> tresult {
        kNotImplemented
    }

    /// Each edit in the group is told on its own.
    unsafe fn startGroupEdit(&self) -> tresult {
        kResultOk
    }

    unsafe fn finishGroupEdit(&self) -> tresult {
        kResultOk
    }
}

/// Bytes a plug-in writes its state into or reads it from.
#[derive(Default)]
pub struct Stream {
    bytes: RefCell<Vec<u8>>,
    at: RefCell<usize>,
}

impl Class for Stream {
    type Interfaces = (IBStream,);
}

impl Stream {
    /// A stream to read `bytes` from.
    pub fn of(bytes: &[u8]) -> Stream {
        Stream {
            bytes: RefCell::new(bytes.to_vec()),
            at: RefCell::new(0),
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes.into_inner()
    }

    /// What's been written, copied.
    pub fn bytes(&self) -> Vec<u8> {
        self.bytes.borrow().clone()
    }

    /// Back to the start, to be read again.
    pub fn rewind(&self) {
        *self.at.borrow_mut() = 0;
    }
}

impl IBStreamTrait for Stream {
    unsafe fn read(&self, buffer: *mut c_void, wanted: int32, read: *mut int32) -> tresult {
        let (bytes, mut at) = (self.bytes.borrow(), self.at.borrow_mut());
        let count = usize::try_from(wanted).unwrap_or(0).min(bytes.len().saturating_sub(*at));
        // SAFETY: the plug-in's buffer holds `wanted` bytes; `count` is no more.
        unsafe { std::ptr::copy_nonoverlapping(bytes[*at..].as_ptr(), buffer.cast::<u8>(), count) };
        *at += count;
        if !read.is_null() {
            // SAFETY: the plug-in's out-parameter.
            unsafe { *read = count as int32 };
        }
        kResultOk
    }

    unsafe fn write(&self, buffer: *mut c_void, count: int32, written: *mut int32) -> tresult {
        let Ok(count) = usize::try_from(count) else {
            return kInvalidArgument;
        };
        let (mut bytes, mut at) = (self.bytes.borrow_mut(), self.at.borrow_mut());
        // SAFETY: the plug-in's buffer holds `count` bytes.
        let from = unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), count) };
        let end = *at + count;
        if bytes.len() < end {
            bytes.resize(end, 0);
        }
        bytes[*at..end].copy_from_slice(from);
        *at = end;
        if !written.is_null() {
            // SAFETY: the plug-in's out-parameter.
            unsafe { *written = count as int32 };
        }
        kResultOk
    }

    unsafe fn seek(&self, position: int64, mode: int32, result: *mut int64) -> tresult {
        let len = self.bytes.borrow().len() as i64;
        let mut at = self.at.borrow_mut();
        let from = match mode as u32 {
            m if m == IStreamSeekMode_::kIBSeekSet as u32 => 0,
            m if m == IStreamSeekMode_::kIBSeekCur as u32 => *at as i64,
            m if m == IStreamSeekMode_::kIBSeekEnd as u32 => len,
            _ => return kInvalidArgument,
        };
        let Some(to) = from.checked_add(position).filter(|to| *to >= 0) else {
            return kResultFalse;
        };
        *at = to as usize;
        if !result.is_null() {
            // SAFETY: the plug-in's out-parameter.
            unsafe { *result = to };
        }
        kResultOk
    }

    unsafe fn tell(&self, position: *mut int64) -> tresult {
        if position.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the plug-in's out-parameter.
        unsafe { *position = *self.at.borrow() as int64 };
        kResultOk
    }
}

#[cfg(test)]
mod tests {
    use vst3::ComRef;

    use super::*;

    /// A message's attribute list, as one half of a plug-in reads it.
    fn attributes_of(message: &ComRef<'_, IMessage>) -> Option<vst3::ComPtr<IAttributeList>> {
        // SAFETY: a live message; its list is borrowed, so it's taken as a new reference.
        unsafe { ComRef::from_raw(message.getAttributes()) }.map(|list| list.to_com_ptr())
    }

    /// What `createInstance` makes for `iid`, as that interface.
    fn made<I: Interface>(iid: &[u8; 16]) -> Option<vst3::ComPtr<I>> {
        let host = ComWrapper::new(HostApplication);
        let mut id: TUID = iid.map(|byte| byte as _);
        let mut object = std::ptr::null_mut();
        // SAFETY: our ids and out-parameter.
        let result = unsafe { host.createInstance(&mut id, &mut id, &mut object) };
        // SAFETY: what it made, with the one reference that's ours.
        (result == kResultOk)
            .then(|| unsafe { vst3::ComPtr::from_raw(object.cast::<I>()) })
            .flatten()
    }

    #[test]
    fn the_host_makes_a_message_whose_attributes_carry_every_kind_of_value() {
        let message = made::<IMessage>(&IMessage::IID).expect("a message");
        // SAFETY: a live message and our zero-ended strings and values, as a plug-in uses them.
        unsafe {
            message.setMessageID(c"Meter".as_ptr());
            assert_eq!(CStr::from_ptr(message.getMessageID()), c"Meter");
            let list = attributes_of(&message.as_com_ref()).expect("its attributes");
            assert_eq!(list.setInt(c"count".as_ptr(), -7), kResultOk);
            assert_eq!(list.setFloat(c"level".as_ptr(), 0.25), kResultOk);
            let text: Vec<TChar> = "dB".encode_utf16().chain([0]).map(|c| c as TChar).collect();
            assert_eq!(list.setString(c"unit".as_ptr(), text.as_ptr()), kResultOk);
            assert_eq!(list.setBinary(c"bytes".as_ptr(), b"abc".as_ptr().cast(), 3), kResultOk);
            let (mut int, mut float) = (0, 0.0);
            assert_eq!(list.getInt(c"count".as_ptr(), &mut int), kResultOk);
            assert_eq!(list.getFloat(c"level".as_ptr(), &mut float), kResultOk);
            assert_eq!((int, float), (-7, 0.25));
            let mut read: [TChar; 2] = [9; 2];
            assert_eq!(list.getString(c"unit".as_ptr(), read.as_mut_ptr(), 4), kResultOk);
            assert_eq!(read, ['d' as TChar, 0], "cut to fit, ending in zero");
            let (mut data, mut size) = (std::ptr::null(), 0);
            assert_eq!(list.getBinary(c"bytes".as_ptr(), &mut data, &mut size), kResultOk);
            assert_eq!(std::slice::from_raw_parts(data.cast::<u8>(), size as usize), b"abc");
            assert_eq!(list.getInt(c"level".as_ptr(), &mut int), kResultFalse, "a float isn't an int");
            assert_eq!(list.getInt(c"none".as_ptr(), &mut int), kResultFalse);
        }
    }

    #[test]
    fn the_host_makes_an_attribute_list_alone_and_nothing_else() {
        let list = made::<IAttributeList>(&IAttributeList::IID).expect("a list");
        let mut int = 0;
        // SAFETY: a live list; our names and out-parameter.
        unsafe {
            list.setInt(c"n".as_ptr(), 3);
            list.getInt(c"n".as_ptr(), &mut int);
        }
        assert_eq!(int, 3);
        assert!(made::<IMessage>(&IBStream::IID).is_none());
    }

    #[test]
    fn a_class_id_reads_back_as_itself() {
        let id = vst3::uid(0x46545356, 0x33474149, 0x4E44454C, 0x41590001);
        assert_eq!(class_id_text(&id), "46545356334741494E44454C41590001");
        assert_eq!(class_id_of("46545356334741494e44454c41590001"), Some(id));
        assert_eq!(class_id_of("not an id"), None);
    }

    #[test]
    fn a_stream_keeps_what_was_written_and_reads_it_back() {
        let stream = Stream::default();
        let mut bytes = *b"state bytes";
        let mut moved = 0;
        // SAFETY: our own buffer and outs.
        unsafe { stream.write(bytes.as_mut_ptr().cast(), 11, &mut moved) };
        assert_eq!(moved, 11);
        stream.rewind();
        let mut back = [0u8; 20];
        // SAFETY: our own buffer and outs; more asked than there is.
        unsafe { stream.read(back.as_mut_ptr().cast(), 20, &mut moved) };
        assert_eq!((moved, &back[..11]), (11, &b"state bytes"[..]));
        let mut at = 0;
        // SAFETY: our own outs.
        unsafe { stream.seek(-5, IStreamSeekMode_::kIBSeekEnd as int32, &mut at) };
        assert_eq!(at, 6);
        assert_eq!(stream.into_bytes(), b"state bytes");
    }
}
