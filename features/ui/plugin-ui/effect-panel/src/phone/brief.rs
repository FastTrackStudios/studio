//! A value in the few letters that fit on a knob's cap.

/// `text`, a control's readout (`5.50 kHz`, `-17.0 dB`), as its number and
/// the unit under it. `signed`: it has two sides, and says which.
#[must_use]
pub fn brief(text: &str, signed: bool) -> (String, String) {
    let text = text.trim();
    if text == "-inf dB" {
        return ("−∞".into(), "dB".into());
    }
    let end = text
        .char_indices()
        .find(|(at, c)| !(c.is_ascii_digit() || *c == '.' || (*at == 0 && *c == '-')))
        .map_or(text.len(), |(at, _)| at);
    let (number, unit) = (&text[..end], text[end..].trim());
    let Ok(value) = number.parse::<f64>() else {
        return (text.into(), String::new());
    };
    let of = |value: f64, decimals: usize, unit: &str| (figure(value, decimals, signed), unit.to_owned());
    match unit {
        "Hz" if value >= 1000.0 => of(value / 1000.0, 1, "kHz"),
        "Hz" => of(value, usize::from(value < 100.0 && value.fract() != 0.0), "Hz"),
        "kHz" => of(value, 1, "kHz"),
        "ms" if value >= 1000.0 => of(value / 1000.0, 2, "s"),
        "ms" => of(value, usize::from(value < 100.0 && value.fract() != 0.0), "ms"),
        "%" => of(value, 0, "%"),
        "%L" => (number.into(), "left".into()),
        "%R" => (number.into(), "right".into()),
        ":1" => (
            format!("{}:1", figure(value, usize::from(value.fract() != 0.0), false)),
            String::new(),
        ),
        // As many figures as it came with.
        unit => of(value, number.split_once('.').map_or(0, |(_, after)| after.len()), unit),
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
        let says = |text: &str, signed: bool| {
            let (number, unit) = brief(text, signed);
            format!("{number}|{unit}")
        };
        assert_eq!(says("-17.0 dB", true), "−17.0|dB");
        assert_eq!(says("3.5 dB", true), "+3.5|dB");
        assert_eq!(says("-0.0 dB", true), "0.0|dB", "nothing has no sign");
        assert_eq!(says("-inf dB", false), "−∞|dB");
        assert_eq!(says("4.30 kHz", false), "4.3|kHz");
        assert_eq!(says("440.0 Hz", false), "440|Hz");
        assert_eq!(says("62.5 Hz", false), "62.5|Hz");
        assert_eq!(says("0.1 ms", false), "0.1|ms");
        assert_eq!(says("1250.0 ms", false), "1.25|s");
        assert_eq!(says("50.0 %", false), "50|%");
        assert_eq!(says("4.0:1", false), "4:1|");
        assert_eq!(says("30%L", false), "30|left");
        assert_eq!(says("0.71", false), "0.71|");
        assert_eq!(says("1/8 dotted", false), "1/8 dotted|", "a note is no number");
        assert_eq!(says("Opto", false), "Opto|");
    }
}
