//! The `ProjectData` record stream, read the way the format specification
//! reads it: every record is a 36-byte header and a payload, and every
//! offset the readers quote is **from the start of the record** (so
//! `raw[0x24]` is the first payload byte).
//!
//! Ported from LogicProFormatWriter (see the crate's `NOTICE`): its
//! `ProjectData.parse`, which every decoder in `PROJECTDATA_FORMAT.md` is
//! written against. Keeping its offsets means each decoder here can be
//! checked against that specification line by line.
//!
//! [`crate::parse::chunk`] reads the same stream into owned chunks for the
//! older interpreter; this one borrows from the file's bytes.

use crate::error::{LogicError, LogicResult};

/// Size of the file's root header.
pub const ROOT_HEADER_SIZE: usize = 0x18;
/// Size of a record's header.
pub const REC_HEADER_SIZE: usize = 0x24;
/// Where a record's payload size (`u32`) sits in its header.
pub const REC_SIZE_OFF: usize = 0x1c;

/// The root header's magic, which a nested root repeats mid-stream.
const MAGIC: [u8; 4] = [0x23, 0x47, 0xc0, 0xab];

/// One record: its on-disk tag (`qSvE`, `gRuA`, …) and its bytes, header included.
#[derive(Debug, Clone, Copy)]
pub struct Rec<'a> {
    /// The tag as written on disk (the human name reversed).
    pub tag: [u8; 4],
    /// The whole record, header then payload.
    pub raw: &'a [u8],
}

impl<'a> Rec<'a> {
    /// Whether this record has the on-disk tag `tag` (e.g. `b"qSvE"`).
    #[must_use]
    pub fn is(&self, tag: &[u8; 4]) -> bool {
        &self.tag == tag
    }

    /// The byte at `off` from the start of the record.
    #[must_use]
    pub fn u8_at(&self, off: usize) -> Option<u8> {
        self.raw.get(off).copied()
    }

    /// The little-endian `u16` at `off`.
    #[must_use]
    pub fn u16_at(&self, off: usize) -> Option<u16> {
        u16_at(self.raw, off)
    }

    /// The little-endian `u32` at `off`.
    #[must_use]
    pub fn u32_at(&self, off: usize) -> Option<u32> {
        u32_at(self.raw, off)
    }

    /// The bytes `from..to`, clipped to the record.
    #[must_use]
    pub fn slice(&self, from: usize, to: usize) -> &'a [u8] {
        clip(self.raw, from, to)
    }

    /// The payload, as its header's size says (clipped to the record).
    #[must_use]
    pub fn payload(&self) -> &'a [u8] {
        let size = self.u32_at(REC_SIZE_OFF).unwrap_or(0) as usize;
        clip(self.raw, REC_HEADER_SIZE, REC_HEADER_SIZE.saturating_add(size))
    }
}

/// The little-endian `u16` at `off` in `b`.
#[must_use]
pub fn u16_at(b: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    Some(u16::from_le_bytes(b.get(off..end)?.try_into().ok()?))
}

/// The little-endian `u32` at `off` in `b`.
#[must_use]
pub fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    Some(u32::from_le_bytes(b.get(off..end)?.try_into().ok()?))
}

/// The little-endian `u64` at `off` in `b`.
#[must_use]
pub fn u64_at(b: &[u8], off: usize) -> Option<u64> {
    let end = off.checked_add(8)?;
    Some(u64::from_le_bytes(b.get(off..end)?.try_into().ok()?))
}

/// `b[from..to]`, with both ends clipped to the slice.
#[must_use]
pub fn clip(b: &[u8], from: usize, to: usize) -> &[u8] {
    let to = to.min(b.len());
    b.get(from.min(to)..to).unwrap_or(&[])
}

/// Every record of a `ProjectData` file, in file order.
///
/// # Errors
///
/// [`LogicError::TooShort`] and [`LogicError::BadMagic`] for a file that is
/// not `ProjectData`; [`LogicError::TruncatedChunkHeader`] and
/// [`LogicError::TruncatedChunkData`] for a record that runs past the end.
pub fn records(data: &[u8]) -> LogicResult<Vec<Rec<'_>>> {
    if data.len() < ROOT_HEADER_SIZE {
        return Err(LogicError::TooShort { len: data.len() });
    }
    let magic = u16::from_be_bytes([data[0], data[1]]);
    if magic != 0x2347 {
        return Err(LogicError::BadMagic { actual: magic });
    }

    let mut out = Vec::new();
    let mut pos = ROOT_HEADER_SIZE;
    while pos < data.len() {
        let Some(tag) = data.get(pos..pos + 4).and_then(|t| <[u8; 4]>::try_from(t).ok()) else {
            return Err(LogicError::TruncatedChunkHeader { offset: pos });
        };
        // A nested root header is sized by its own length field, a record by the payload size.
        let size = if tag == MAGIC {
            u32_at(data, pos + 0x10).map(|n| ROOT_HEADER_SIZE.saturating_add(n as usize))
        } else {
            u32_at(data, pos + REC_SIZE_OFF).map(|n| REC_HEADER_SIZE.saturating_add(n as usize))
        };
        let Some(size) = size else {
            return Err(LogicError::TruncatedChunkHeader { offset: pos });
        };
        if size < REC_HEADER_SIZE.min(ROOT_HEADER_SIZE) || pos + size > data.len() {
            return Err(LogicError::TruncatedChunkData {
                chunk_type: String::from_utf8_lossy(&tag).into_owned(),
                offset: pos,
                size: size as u64,
            });
        }
        out.push(Rec {
            tag,
            raw: &data[pos..pos + size],
        });
        pos += size;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(tag: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut r = vec![0u8; REC_HEADER_SIZE];
        r[..4].copy_from_slice(tag);
        r[REC_SIZE_OFF..REC_SIZE_OFF + 4].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        r.extend_from_slice(payload);
        r
    }

    fn file(records: &[Vec<u8>]) -> Vec<u8> {
        let mut f = vec![0u8; ROOT_HEADER_SIZE];
        f[..4].copy_from_slice(&MAGIC);
        for r in records {
            f.extend_from_slice(r);
        }
        f
    }

    #[test]
    fn records_come_back_in_file_order_with_their_payloads() {
        let data = file(&[record(b"gnoS", &[1, 2, 3]), record(b"qSvE", &[]), record(b"karT", &[9; 10])]);
        let recs = records(&data).expect("a well-formed file");
        let tags: Vec<_> = recs.iter().map(|r| r.tag).collect();
        assert_eq!(tags, [*b"gnoS", *b"qSvE", *b"karT"]);
        assert_eq!(recs[0].payload(), [1, 2, 3]);
        assert_eq!(recs[1].payload(), [] as [u8; 0]);
        assert_eq!(recs[2].raw.len(), REC_HEADER_SIZE + 10);
    }

    #[test]
    fn offsets_count_from_the_start_of_the_record() {
        let data = file(&[record(b"qSvE", &[0x78, 0x56, 0x34, 0x12])]);
        let recs = records(&data).unwrap();
        assert_eq!(recs[0].u32_at(REC_HEADER_SIZE), Some(0x1234_5678));
        assert_eq!(recs[0].u16_at(REC_HEADER_SIZE), Some(0x5678));
        assert_eq!(
            recs[0].u32_at(REC_HEADER_SIZE + 2),
            None,
            "a read past the end is None, not a panic"
        );
    }

    #[test]
    fn a_record_that_runs_past_the_end_is_an_error() {
        let mut data = file(&[record(b"qSvE", &[0; 8])]);
        data.truncate(data.len() - 1);
        assert!(matches!(records(&data), Err(LogicError::TruncatedChunkData { .. })));
    }

    #[test]
    fn a_file_that_is_not_project_data_is_refused() {
        assert!(matches!(records(&[0; 4]), Err(LogicError::TooShort { len: 4 })));
        assert!(matches!(records(&[0u8; 40]), Err(LogicError::BadMagic { actual: 0 })));
    }
}
