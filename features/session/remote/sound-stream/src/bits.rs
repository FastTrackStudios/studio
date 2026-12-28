//! Bits, most significant first.

use crate::StreamError;

pub struct Writer<'a> {
    out: &'a mut Vec<u8>,
    /// Bits not written yet, in the low `held` bits.
    held_bits: u64,
    held: u32,
}

impl<'a> Writer<'a> {
    pub fn new(out: &'a mut Vec<u8>) -> Self {
        Self {
            out,
            held_bits: 0,
            held: 0,
        }
    }

    /// The low `count` bits of `value`; at most 48 at once.
    pub fn put(&mut self, value: u64, count: u32) {
        debug_assert!(count <= 48, "{count} bits at once");
        self.held_bits = (self.held_bits << count) | (value & ((1 << count) - 1));
        self.held += count;
        while self.held >= 8 {
            self.held -= 8;
            self.out.push((self.held_bits >> self.held) as u8);
        }
    }

    /// The last bits, filled up to a byte with zeros.
    pub fn finish(mut self) {
        if self.held > 0 {
            self.put(0, 8 - self.held);
        }
    }
}

pub struct Reader<'a> {
    bytes: &'a [u8],
    /// The bit read next.
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub fn take(&mut self, count: u32) -> Result<u64, StreamError> {
        let end = self.at + count as usize;
        if end > self.bytes.len() * 8 {
            return Err(StreamError::Short);
        }
        let mut value = 0;
        while self.at < end {
            let in_byte = 8 - self.at % 8;
            let now = in_byte.min(end - self.at);
            let bits = (self.bytes[self.at / 8] >> (in_byte - now)) as u64 & ((1 << now) - 1);
            value = (value << now) | bits;
            self.at += now;
        }
        Ok(value)
    }

    /// How many ones before the next zero, up to `most` (no zero follows then).
    pub fn ones(&mut self, most: u32) -> Result<u32, StreamError> {
        for count in 0..most {
            if self.take(1)? == 0 {
                return Ok(count);
            }
        }
        Ok(most)
    }

    /// Whether only the last byte's filling is left.
    pub fn is_done(&self) -> bool {
        self.at.div_ceil(8) == self.bytes.len()
    }
}
