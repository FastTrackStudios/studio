/// A colour as REAPER writes one (`PEAKCOL`, an item's `COLOR`, a
/// `MARKER`'s): `0x01BBGGRR`, the Win32 `RGB()` order with `0x0100_0000`
/// set to say a colour was chosen (without it REAPER draws its default).
pub fn reaper_color(r: u32, g: u32, b: u32) -> u32 {
    0x0100_0000 | (b & 0xff) << 16 | (g & 0xff) << 8 | (r & 0xff)
}
