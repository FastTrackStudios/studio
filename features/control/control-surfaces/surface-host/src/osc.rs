//! Open Sound Control: a message is an address and its arguments, a packet
//! one message or a bundle of them, everything in fours of bytes, numbers
//! big end first. Only what a surface says is read: numbers, words and
//! switches; a packet that isn't OSC is nothing.

/// One argument.
#[derive(Debug, Clone, PartialEq)]
pub enum Argument {
    Number(f64),
    Text(String),
    Switch(bool),
}

/// One message.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub address: String,
    pub arguments: Vec<Argument>,
}

const BUNDLE: &[u8] = b"#bundle\0";
/// Bundles inside bundles, at most: a packet is somebody else's.
const DEEP: usize = 4;

/// Every message in `packet`, in order; none if any of it can't be read.
#[must_use]
pub fn decode(packet: &[u8]) -> Vec<Message> {
    let mut out = Vec::new();
    match read(packet, DEEP, &mut out) {
        Some(()) => out,
        None => Vec::new(),
    }
}

fn read(packet: &[u8], deep: usize, out: &mut Vec<Message>) -> Option<()> {
    let Some(inside) = packet.strip_prefix(BUNDLE) else {
        out.push(message(packet)?);
        return Some(());
    };
    // Its time: what's asked is done as it comes.
    let mut rest = inside.get(8..)?;
    while !rest.is_empty() {
        let (size, after) = rest.split_first_chunk::<4>()?;
        let size = usize::try_from(u32::from_be_bytes(*size)).ok()?;
        read(after.get(..size)?, deep.checked_sub(1)?, out)?;
        rest = &after[size..];
    }
    Some(())
}

fn message(bytes: &[u8]) -> Option<Message> {
    let (address, rest) = word(bytes)?;
    if !address.starts_with('/') {
        return None;
    }
    // An old sender leaves the kinds out when there are no arguments.
    let (kinds, mut rest) = if rest.is_empty() { (",", rest) } else { word(rest)? };
    let mut arguments = Vec::new();
    for kind in kinds.strip_prefix(',')?.chars() {
        arguments.push(match kind {
            'f' => {
                let (value, after) = rest.split_first_chunk()?;
                rest = after;
                Argument::Number(f64::from(f32::from_be_bytes(*value))).finite()?
            }
            'i' => {
                let (value, after) = rest.split_first_chunk()?;
                rest = after;
                Argument::Number(f64::from(i32::from_be_bytes(*value)))
            }
            'd' => {
                let (value, after) = rest.split_first_chunk()?;
                rest = after;
                Argument::Number(f64::from_be_bytes(*value)).finite()?
            }
            's' => {
                let (text, after) = word(rest)?;
                rest = after;
                Argument::Text(text.to_owned())
            }
            'T' => Argument::Switch(true),
            'F' => Argument::Switch(false),
            _ => return None,
        });
    }
    Some(Message {
        address: address.to_owned(),
        arguments,
    })
}

impl Argument {
    fn finite(self) -> Option<Argument> {
        match self {
            Argument::Number(value) if !value.is_finite() => None,
            other => Some(other),
        }
    }
}

/// The text `bytes` start with, ended by a zero and filled up to fours, and
/// what's after it.
fn word(bytes: &[u8]) -> Option<(&str, &[u8])> {
    let end = bytes.iter().position(|byte| *byte == 0)?;
    let text = std::str::from_utf8(&bytes[..end]).ok()?;
    Some((text, bytes.get((end / 4 + 1) * 4..)?))
}

fn put(out: &mut Vec<u8>, text: &str) {
    out.extend(text.bytes().filter(|byte| *byte != 0));
    out.push(0);
    out.resize(out.len().next_multiple_of(4), 0);
}

/// `message` as a packet.
#[must_use]
pub fn encode(message: &Message) -> Vec<u8> {
    let kind = |argument: &Argument| match argument {
        Argument::Number(_) => 'f',
        Argument::Text(_) => 's',
        Argument::Switch(true) => 'T',
        Argument::Switch(false) => 'F',
    };
    let mut out = Vec::new();
    put(&mut out, &message.address);
    put(
        &mut out,
        &std::iter::once(',').chain(message.arguments.iter().map(kind)).collect::<String>(),
    );
    for argument in &message.arguments {
        match argument {
            Argument::Number(value) => out.extend((*value as f32).to_be_bytes()),
            Argument::Text(text) => put(&mut out, text),
            Argument::Switch(_) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(address: &str, arguments: Vec<Argument>) -> Message {
        Message {
            address: address.into(),
            arguments,
        }
    }

    #[test]
    fn a_message_is_written_as_the_standard_has_it_and_read_back() {
        let level = say("/strip/1/volume", vec![Argument::Number(0.5)]);
        let bytes = encode(&level);
        assert_eq!(bytes, b"/strip/1/volume\0,f\0\0\x3f\0\0\0");
        let all = say(
            "/a",
            vec![
                Argument::Text("Kick".into()),
                Argument::Number(-1.0),
                Argument::Switch(true),
                Argument::Switch(false),
            ],
        );
        assert_eq!((decode(&bytes), decode(&encode(&all))), (vec![level], vec![all]));
    }

    #[test]
    fn a_bundle_is_its_messages_in_order() {
        let (one, two) = (say("/bank/next", vec![]), say("/strip/2/mute", vec![Argument::Number(1.0)]));
        let bundle = |parts: &[Vec<u8>]| {
            let mut out = [BUNDLE, &[0; 8]].concat();
            for part in parts {
                out.extend(u32::try_from(part.len()).unwrap().to_be_bytes());
                out.extend(part);
            }
            out
        };
        let packet = bundle(&[encode(&one), bundle(&[encode(&two)])]);
        assert_eq!(decode(&packet), [one, two]);
        let deep = (0..9).fold(bundle(&[]), |inside, _| bundle(&[inside]));
        assert_eq!(decode(&deep), [], "and one that never ends is nothing");
    }

    #[test]
    fn what_isnt_osc_is_nothing() {
        let good = encode(&say("/strip/1/volume", vec![Argument::Number(0.5)]));
        for cut in 0..good.len() {
            // Cut after its address it says no kinds: a message with none.
            assert!(decode(&good[..cut]).iter().all(|message| message.arguments.is_empty()), "{cut}");
        }
        let bytes = |text: &[u8]| decode(text).len();
        assert_eq!(bytes(b"hello\0\0\0"), 0);
        assert_eq!(bytes(b"/a\0\0,f\0\0\x7f\xc0\0\0"), 0, "not a number");
        assert_eq!(bytes(b"/a\0\0,b\0\0\0\0\0\0"), 0, "a kind no surface sends");
        assert_eq!(bytes(b"#bundle\0\0\0\0\0\0\0\0\0\xff\xff\xff\xff"), 0);
    }
}
