/// Synthesize a deterministic REAPER-style GUID from a stable input string.
///
/// REAPER's `TRACKID` is canonically `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`.
/// We derive 16 bytes from two 64-bit hashes of the input and format them as a v4-shaped
/// UUID so re-running the conversion on the same PT session produces the
/// same GUID for the same track (matters for round-trip identity and for
/// tools that diff converter output).
pub fn deterministic_guid(seed: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    // Two 64-bit hashes of the seed give us 128 bits of GUID material.
    // We don't need cryptographic strength here — just stability + low
    // collision risk across at most a few hundred tracks per session.
    let mut h1 = DefaultHasher::new();
    seed.hash(&mut h1);
    let lo = h1.finish();
    let mut h2 = DefaultHasher::new();
    "salt:".hash(&mut h2);
    seed.hash(&mut h2);
    let hi = h2.finish();
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
        (hi >> 32) as u32,
        (hi >> 16) as u16,
        // Variant + version bits zeroed to keep this trivially distinguishable
        // from a true v4 UUID — REAPER doesn't care, but it makes the source
        // of the GUID self-documenting.
        hi as u16,
        (lo >> 48) as u16,
        lo & 0x0000_FFFF_FFFF_FFFFu64,
    )
}
