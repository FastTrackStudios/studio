//! A value in the few letters that fit on a knob's cap.

/// `text`, a control's readout (`5.50 kHz`, `-17.0 dB`), as its number alone
/// (`5.5k`, `−17.0`): the unit is said while it is held. `signed`: it has two
/// sides, and says which.
#[must_use]
pub fn brief(text: &str, signed: bool) -> String {
    let text = text.trim();
    if text == "-inf dB" {
        return "−∞".into();
    }
    let end = text
        .char_indices()
        .find(|(at, c)| !(c.is_ascii_digit() || *c == '.' || (*at == 0 && *c == '-')))
        .map_or(text.len(), |(at, _)| at);
    let (number, unit) = (&text[..end], text[end..].trim());
    let Ok(value) = number.parse::<f64>() else {
        return text.into();
    };
    let of = |value: f64, decimals: usize| figure(value, decimals, signed);
    let decimals = number.split_once('.').map_or(0, |(_, after)| after.len());
    let short = |value: f64| usize::from(value < 100.0 && value.fract() != 0.0);
    match unit {
        note if note.starts_with('/') => text.into(),
        "Hz" if value >= 1000.0 => of(value / 1000.0, short(value / 1000.0)) + "k",
        "kHz" | "k" => of(value, short(value)) + "k",
        "ms" if value >= 1000.0 => of(value / 1000.0, 2) + "s",
        "Hz" | "ms" => of(value, short(value)),
        "%" => of(value, 0),
        "%L" => format!("{number}L"),
        "%R" => format!("{number}R"),
        ":1" => format!("{}:1", figure(value, usize::from(value.fract() != 0.0), false)),
        // As many figures as it came with.
        "s" => of(value, decimals) + "s",
        _ => of(value, decimals),
    }
}

/// `value` with a real minus, and a plus where it has two sides.
fn figure(value: f64, decimals: usize, signed: bool) -> String {
    let size = format!("{:.decimals$}", value.abs());
    let nothing = size.bytes().all(|b| matches!(b, b'0' | b'.'));
    let sign = match value {
        _ if nothing => "",
        value if value < 0.0 => "−",
        _ if signed => "+",
        _ => "",
    };
    format!("{sign}{size}")
}

#[cfg(test)]
mod tests {
    use super::brief;

    #[test]
    fn a_value_fits_on_a_cap() {
        assert_eq!(brief("-17.0 dB", true), "−17.0");
        assert_eq!(brief("3.5 dB", true), "+3.5");
        assert_eq!(brief("-0.0 dB", true), "0.0", "nothing has no sign");
        assert_eq!(brief("-inf dB", false), "−∞");
        assert_eq!(brief("20.00 kHz", false), "20k");
        assert_eq!(brief("1200 Hz", false), "1.2k");
        assert_eq!(brief("4.30 kHz", false), "4.3k");
        assert_eq!(brief("440.0 Hz", false), "440");
        assert_eq!(brief("62.5 Hz", false), "62.5");
        assert_eq!(brief("0.1 ms", false), "0.1");
        assert_eq!(brief("1250.0 ms", false), "1.25s");
        assert_eq!(brief("50.0 %", false), "50");
        assert_eq!(brief("4.0:1", false), "4:1");
        assert_eq!(brief("30%L", false), "30L");
        assert_eq!(brief("0.71", false), "0.71");
        assert_eq!(brief("1/8 dotted", false), "1/8 dotted", "a note is no number");
        assert_eq!(brief("Opto", false), "Opto");
    }
}
