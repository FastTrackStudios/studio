//! Seekable PCM with 64-bit positions. Scalar and block reads share one sample position.
use crate::{probe, WavFormat};
use hound::{Error, Sample, SampleFormat, WavSpec};
use std::{
    fs::File,
    io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
};

pub struct Reader<R = BufReader<File>> {
    file: R,
    spec: WavSpec,
    offset: u64,
    frames: u64,
    remaining: u64,
}

impl Reader {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        Self::from_stream(BufReader::new(File::open(path)?), path)
    }
}

impl<R: Read + Seek> Reader<R> {
    pub fn from_stream(mut file: R, path: &Path) -> Result<Self, Error> {
        let info = probe::inspect(&mut file, path).map_err(|e| match e {
            crate::AudioFileError::Io(e) => Error::IoError(e),
            _ => Error::FormatError("invalid WAVE header"),
        })?;
        let sample_format = match (info.format, info.bits_per_sample) {
            (WavFormat::Pcm, 8 | 16 | 24 | 32) => SampleFormat::Int,
            (WavFormat::Float, 32) => SampleFormat::Float,
            _ => return Err(Error::Unsupported),
        };
        if info.channels == 0 || info.sample_rate == 0 || info.data_offset == 0 {
            return Err(Error::FormatError("missing WAVE data or format"));
        }
        let spec = WavSpec {
            channels: info.channels,
            sample_rate: info.sample_rate,
            bits_per_sample: info.bits_per_sample,
            sample_format,
        };
        let mut reader = Self {
            file,
            spec,
            offset: info.data_offset,
            frames: info.num_frames,
            remaining: 0,
        };
        reader.seek(0)?;
        Ok(reader)
    }
    pub fn spec(&self) -> WavSpec {
        self.spec
    }
    pub fn duration(&self) -> u64 {
        self.frames
    }
    pub fn seek(&mut self, frame: u64) -> Result<(), Error> {
        let channels = u64::from(self.spec.channels);
        let stride = channels * u64::from(self.spec.bits_per_sample / 8);
        let end = self
            .frames
            .checked_mul(stride)
            .and_then(|n| n.checked_add(self.offset))
            .ok_or(Error::Unsupported)?;
        let left = self.frames.saturating_sub(frame);
        self.file.seek(SeekFrom::Start(end - left * stride))?;
        self.remaining = left * channels;
        Ok(())
    }
    /// Read normalized interleaved samples, returning the complete prefix on
    /// EOF or error. Seek before retrying a short read.
    pub fn read_f32(&mut self, into: &mut [f32]) -> usize {
        let width = usize::from(self.spec.bits_per_sample / 8);
        let mut bytes = [0; 12 * 1024];
        let len = self.remaining.min(into.len() as u64) as usize;
        let mut read = 0;
        for out in into[..len].chunks_mut(bytes.len() / width) {
            let wanted = out.len() * width;
            let mut got = 0;
            while got < wanted {
                match self.file.read(&mut bytes[got..wanted]) {
                    Ok(0) => break,
                    Ok(n) => got += n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let count = got / width;
            decode(self.spec, &bytes[..got], &mut out[..count]);
            read += count;
            if got < wanted {
                break;
            }
        }
        self.remaining -= read as u64;
        read
    }

    fn next_sample<T: Sample>(&mut self) -> Option<Result<T, Error>> {
        self.remaining = self.remaining.checked_sub(1)?;
        let bits = self.spec.bits_per_sample;
        Some(T::read(&mut self.file, self.spec.sample_format, bits / 8, bits))
    }
    pub fn samples<T: Sample>(&mut self) -> impl Iterator<Item = Result<T, Error>> + '_ {
        std::iter::from_fn(|| self.next_sample())
    }
    pub fn into_samples<T: Sample>(mut self) -> impl Iterator<Item = Result<T, Error>> {
        std::iter::from_fn(move || self.next_sample())
    }
}

fn decode(spec: WavSpec, bytes: &[u8], out: &mut [f32]) {
    fn convert<const N: usize>(bytes: &[u8], out: &mut [f32], sample: impl Fn([u8; N]) -> f32) {
        for (dest, &raw) in out.iter_mut().zip(bytes.as_chunks::<N>().0) {
            *dest = sample(raw);
        }
    }
    match (spec.sample_format, spec.bits_per_sample) {
        (SampleFormat::Float, 32) => convert(bytes, out, f32::from_le_bytes),
        (SampleFormat::Int, 8) => convert(bytes, out, |[b]| (f32::from(b) - 128.) / 128.),
        (SampleFormat::Int, 16) => convert(bytes, out, |b| f32::from(i16::from_le_bytes(b)) / 32768.),
        // Left-align the three bytes so the high bit is the sign.
        (SampleFormat::Int, 24) => convert(bytes, out, |[a, b, c]| i32::from_le_bytes([0, a, b, c]) as f32 / 2147483648.),
        (SampleFormat::Int, 32) => convert(bytes, out, |b| i32::from_le_bytes(b) as f32 / 2147483648.),
        _ => unreachable!("checked by Reader::from_stream"),
    }
}

// The 28-byte reservation becomes ds64 without shifting a single sample.
const HEADER: u64 = 80;
pub struct Writer<W: Write + Seek> {
    file: W,
    spec: WavSpec,
    bytes: u64,
    /// The dither's last two numbers: the same take dithers the same.
    noise: [u32; 2],
}

impl Writer<BufWriter<File>> {
    pub fn create(path: impl AsRef<Path>, spec: WavSpec) -> Result<Self, Error> {
        Self::new(BufWriter::new(File::create(path)?), spec)
    }
}

impl<W: Write + Seek> Writer<W> {
    pub fn new(mut file: W, spec: WavSpec) -> Result<Self, Error> {
        let tag = match (spec.sample_format, spec.bits_per_sample) {
            (SampleFormat::Int, 8 | 16 | 24 | 32) => 1u16,
            (SampleFormat::Float, 32) => 3,
            _ => return Err(Error::Unsupported),
        };
        let stride = spec
            .channels
            .checked_mul(spec.bits_per_sample / 8)
            .filter(|&n| n > 0)
            .ok_or(Error::Unsupported)?;
        let rate = spec.sample_rate.checked_mul(u32::from(stride)).ok_or(Error::Unsupported)?;
        file.write_all(b"RIFFH\0\0\0WAVEJUNK\x1c\0\0\0")?;
        file.write_all(&[0; 28])?;
        file.write_all(b"fmt \x10\0\0\0")?;
        file.write_all(&tag.to_le_bytes())?;
        file.write_all(&spec.channels.to_le_bytes())?;
        file.write_all(&spec.sample_rate.to_le_bytes())?;
        file.write_all(&rate.to_le_bytes())?;
        file.write_all(&stride.to_le_bytes())?;
        file.write_all(&spec.bits_per_sample.to_le_bytes())?;
        file.write_all(b"data\0\0\0\0")?;
        Ok(Self {
            file,
            spec,
            bytes: 0,
            noise: [0x9e37_79b9, 0x7f4a_7c15],
        })
    }
    /// A step of 16 bits' triangular dither: from −1 to 1 of its smallest
    /// step, the middle likeliest.
    fn dither(&mut self) -> f64 {
        self.noise = self.noise.map(|mut n| {
            n ^= n << 13;
            n ^= n >> 17;
            n ^ (n << 5)
        });
        let [a, b] = self.noise.map(|n| f64::from(n) / f64::from(u32::MAX));
        a - b
    }

    /// A recorded sample, saturated only for the integer take formats, and
    /// dithered down to 16 bits.
    pub fn write_input(&mut self, sample: f32) -> Result<(), Error> {
        if self.spec.sample_format == SampleFormat::Float {
            self.write_sample(sample)
        } else {
            let full = (1u32 << (self.spec.bits_per_sample - 1)) as f64;
            let dither = if self.spec.bits_per_sample == 16 { self.dither() } else { 0.0 };
            self.write_sample((f64::from(sample) * full + dither).round().clamp(-full, full - 1.) as i32)
        }
    }

    pub fn write_sample<T: Sample>(&mut self, value: T) -> Result<(), Error> {
        value.write(&mut self.file, self.spec.bits_per_sample)?;
        self.bytes += u64::from(self.spec.bits_per_sample / 8);
        Ok(())
    }
    pub fn flush(&mut self) -> Result<(), Error> {
        self.checkpoint(&[])
    }
    pub fn finalize(self) -> Result<(), Error> {
        self.finish_with(&[])
    }
    pub fn finish_with(mut self, chunks: &[u8]) -> Result<(), Error> {
        self.checkpoint(chunks)
    }
    fn checkpoint(&mut self, chunks: &[u8]) -> Result<(), Error> {
        let stride = u64::from(self.spec.channels) * u64::from(self.spec.bits_per_sample / 8);
        if self.bytes % stride != 0 {
            return Err(Error::UnfinishedSample);
        }
        if self.bytes % 2 != 0 {
            self.file.write_all(&[0])?
        }
        self.file.write_all(chunks)?;
        let size = HEADER - 8 + self.bytes + (self.bytes & 1) + chunks.len() as u64;
        sizes(&mut self.file, size, self.bytes, self.bytes / stride)?;
        self.file.seek(SeekFrom::Start(HEADER + self.bytes))?;
        self.file.flush()?;
        Ok(())
    }
}

fn sizes(file: &mut (impl Write + Seek), size: u64, data: u64, frames: u64) -> Result<(), Error> {
    let large = size > u64::from(u32::MAX);
    if large {
        file.seek(SeekFrom::Start(20))?;
        for n in [size, data, frames] {
            file.write_all(&n.to_le_bytes())?
        }
        file.seek(SeekFrom::Start(12))?;
        file.write_all(b"ds64")?;
    }
    file.seek(SeekFrom::Start(76))?;
    file.write_all(&if large { u32::MAX } else { data as u32 }.to_le_bytes())?;
    file.seek(SeekFrom::Start(4))?;
    file.write_all(&if large { u32::MAX } else { size as u32 }.to_le_bytes())?;
    if large {
        file.seek(SeekFrom::Start(0))?;
        file.write_all(b"RF64")?
    }
    Ok(())
}

/// Restore a recorder checkpoint if the process died between the size
/// writes. Only our reserved, data-last layout is repairable.
/// A matching or older-format file needs no write access.
pub fn recover_take(path: &Path, frames: u64, rate: u32) -> Result<(), Error> {
    use std::io::Read;
    let mut head = [0; HEADER as usize];
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    if length < HEADER {
        return Ok(());
    }
    file.read_exact(&mut head)?;
    let channels = u16::from_le_bytes([head[58], head[59]]);
    let bytes = match (&head[56..58], &head[70..72]) {
        ([3, 0], [32, 0]) => 4,
        ([1, 0], [24, 0]) => 3,
        ([1, 0], [16, 0]) => 2,
        _ => return Ok(()),
    };
    if !matches!(channels, 1 | 2)
        || &head[8..12] != b"WAVE"
        || &head[16..20] != b"\x1c\0\0\0"
        || &head[48..56] != b"fmt \x10\0\0\0"
        || head[60..64] != rate.to_le_bytes()
        || &head[72..76] != b"data"
    {
        return Ok(());
    }
    let stride = u64::from(channels) * bytes;
    let data = frames
        .checked_mul(stride)
        .filter(|n| *n <= length - HEADER)
        .ok_or(Error::FormatError("short recording"))?;
    let size = data + (data & 1) + HEADER - 8;
    // A later, complete header can be ahead of the log. Keep those samples.
    // A clean close can leave its log behind. Recognise only the writer's
    // complete trailing BWF chunk, never an arbitrary half-written size.
    let mut valid_size = |d: u64, declared: u64| {
        let Some(base) = d.checked_add(HEADER - 8 + (d & 1)) else {
            return false;
        };
        if base == declared {
            return true;
        }
        if declared.checked_sub(base) != Some(610) || declared.checked_add(8) != Some(length) {
            return false;
        }
        let mut chunk = [0; 8];
        file.seek(SeekFrom::End(-610)).is_ok()
            && file.read_exact(&mut chunk).is_ok()
            && &chunk[..4] == b"bext"
            && chunk[4..] == 602u32.to_le_bytes()
    };
    let declared = if &head[..4] == b"RF64" && &head[12..16] == b"ds64" && head[76..] == [255; 4] && head[4..8] == [255; 4] {
        let d = u64::from_le_bytes(head[28..36].try_into().unwrap());
        (valid_size(d, u64::from_le_bytes(head[20..28].try_into().unwrap()))
            && d / stride == u64::from_le_bytes(head[36..44].try_into().unwrap()))
        .then_some(d)
    } else if &head[..4] == b"RIFF" && &head[12..16] == b"JUNK" {
        let d = u64::from(u32::from_le_bytes(head[76..].try_into().unwrap()));
        valid_size(d, u64::from(u32::from_le_bytes(head[4..8].try_into().unwrap()))).then_some(d)
    } else {
        None
    };
    if declared.is_some_and(|n| n >= data && n <= length - HEADER && n % stride == 0) {
        return Ok(());
    }
    let mut out = File::options().write(true).open(path)?;
    if data & 1 != 0 && length == HEADER + data {
        out.seek(SeekFrom::End(0))?;
        out.write_all(&[0])?;
        out.seek(SeekFrom::Start(0))?;
    }
    if size <= u64::from(u32::MAX) {
        out.write_all(b"RIFF")?;
        out.seek(SeekFrom::Start(12))?;
        out.write_all(b"JUNK")?;
    }
    sizes(&mut out, size, data, frames)?;
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn scalar<R: Read + Seek>(reader: &mut Reader<R>, out: &mut [f32]) {
        let spec = reader.spec();
        if spec.sample_format == SampleFormat::Float {
            for (sample, dest) in reader.samples::<f32>().zip(out) {
                *dest = sample.unwrap();
            }
        } else {
            let scale = (1_i64 << (spec.bits_per_sample - 1)) as f32;
            for (sample, dest) in reader.samples::<i32>().zip(out) {
                *dest = sample.unwrap() as f32 / scale;
            }
        }
    }

    #[test]
    fn blocks_match_scalar_across_seeks_and_stop_at_partial_samples() {
        for bits in [8, 16, 24, 32, 0] {
            let mut file = Cursor::new(Vec::new());
            let mut format = spec();
            if bits != 0 {
                format.bits_per_sample = bits;
                format.sample_format = SampleFormat::Int;
            }
            let mut writer = Writer::new(&mut file, format).unwrap();
            for x in [-1., -0., 1., -0.00001, 0.3, -0.4].into_iter().cycle().take(20004) {
                writer.write_input(x).unwrap();
            }
            writer.finalize().unwrap();
            file.set_position(0);
            let mut reader = Reader::from_stream(file, Path::new("test.wav")).unwrap();
            let mut expected = vec![0.; 20004];
            scalar(&mut reader, &mut expected);
            reader.seek(0).unwrap();
            let mut samples = vec![2.; expected.len() + 1];
            assert_eq!(reader.read_f32(&mut samples[..5]), 5);
            assert_eq!(reader.read_f32(&mut samples[5..]), expected.len() - 5);
            assert_eq!(samples.pop(), Some(2.));
            assert!(samples.iter().zip(&expected).all(|(a, b)| a.to_bits() == b.to_bits()));
            reader.seek(2).unwrap();
            reader.file.get_mut().pop();
            assert_eq!(reader.read_f32(&mut samples), expected.len() - 3);
            assert_eq!(samples[0], expected[2]);
        }
    }

    #[test]
    #[ignore = "set WAVE_BENCH to a recording and run in release mode"]
    fn compare_block_reader() {
        use std::time::Instant;
        let mut reader = Reader::open(std::env::var_os("WAVE_BENCH").unwrap()).unwrap();
        let mut samples = vec![0.; reader.duration() as usize * usize::from(reader.spec().channels)];
        assert_eq!(reader.read_f32(&mut samples), samples.len());
        let mut expected = samples.clone();
        for _ in 0..5 {
            reader.seek(0).unwrap();
            let start = Instant::now();
            scalar(&mut reader, &mut expected);
            let old = start.elapsed();
            reader.seek(0).unwrap();
            let start = Instant::now();
            assert_eq!(reader.read_f32(&mut samples), samples.len());
            eprintln!("{} samples, scalar {old:?}, blocks {:?}", samples.len(), start.elapsed());
            assert!(samples.iter().zip(&expected).all(|(a, b)| a.to_bits() == b.to_bits()));
        }
    }

    #[test]
    fn packed_take_recovers_an_odd_number_of_frames() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("packed-take-{}.wav", std::process::id()));
        let format = WavSpec {
            channels: 1,
            bits_per_sample: 24,
            sample_format: SampleFormat::Int,
            ..spec()
        };
        let mut writer = Writer::create(&path, format).unwrap();
        for sample in [-2., 0.25, 2.] {
            writer.write_input(sample).unwrap();
        }
        writer.finalize().unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[76..80].fill(0);
        bytes.pop();
        std::fs::write(&path, bytes).unwrap();
        recover_take(&path, 3, format.sample_rate).unwrap();
        let mut reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec(), format);
        assert_eq!(
            reader.samples::<i32>().collect::<Result<Vec<_>, _>>().unwrap(),
            [-8388608, 2097152, 8388607]
        );
        drop(reader);
        std::fs::remove_file(path).unwrap();
    }

    /// Sixteen bits: a tone under the smallest step is still there on
    /// average, not rounded away; full scale stays in range; and a take cut
    /// short is read back.
    #[test]
    fn a_sixteen_bit_take_is_dithered_and_recovers() {
        let format = WavSpec {
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
            ..spec()
        };
        let path = std::env::temp_dir().join(format!("dithered-take-{}.wav", std::process::id()));
        let quiet = 0.3 / 32_768.0;
        let mut writer = Writer::create(&path, format).unwrap();
        for _ in 0..20_000 {
            writer.write_input(quiet).unwrap();
        }
        writer.write_input(2.0).unwrap();
        writer.write_input(-2.0).unwrap();
        writer.finalize().unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[76..80].fill(0);
        std::fs::write(&path, bytes).unwrap();
        recover_take(&path, 20_002, format.sample_rate).unwrap();
        let read: Vec<i32> = Reader::open(&path).unwrap().samples::<i32>().map(Result::unwrap).collect();
        std::fs::remove_file(path).unwrap();
        assert_eq!(read[20_000..], [32_767, -32_768]);
        let mean = read[..20_000].iter().map(|n| f64::from(*n)).sum::<f64>() / 20_000.0;
        assert!((mean - 0.3).abs() < 0.03, "{mean} of a step, not 0.3");
        assert!(read[..20_000].iter().all(|n| n.abs() <= 1));
    }

    fn spec() -> WavSpec {
        WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
        }
    }

    #[test]
    fn promotion_and_each_interrupted_size_write_recover() {
        let path = std::env::temp_dir().join(format!("take-promotion-{}.wav", std::process::id()));
        let mut file = File::create(&path).unwrap();
        let mut writer = Writer::new(&mut file, spec()).unwrap();
        writer.bytes = (1 << 32) - 80;
        writer.file.seek(SeekFrom::Start(HEADER + writer.bytes)).unwrap();
        writer.write_sample(0.25f32).unwrap();
        writer.flush().unwrap();
        let before = head(&path);
        assert_eq!(&before[..4], b"RIFF");
        let previous = writer.bytes / 4;
        writer.write_sample(-0.5f32).unwrap();
        writer.finish_with(b"JUNK\0\0\0\0").unwrap();
        let after = head(&path);
        assert_eq!(&after[..4], b"RF64");
        assert_eq!(
            u64::from_le_bytes(after[20..28].try_into().unwrap()),
            file.metadata().unwrap().len() - 8
        );
        let mut reader = Reader::open(&path).unwrap();
        reader.seek(previous - 1).unwrap();
        assert_eq!(reader.into_samples::<f32>().collect::<Result<Vec<_>, _>>().unwrap(), [0.25, -0.5]);
        let mut torn = before;
        for range in [20..44, 12..16, 76..80, 4..8, 0..4] {
            for i in range {
                torn[i] = after[i];
                file.seek(SeekFrom::Start(0)).unwrap();
                file.write_all(&torn).unwrap();
                recover_take(&path, previous, 48000).unwrap();
                let mut reader = Reader::open(&path).unwrap();
                reader.seek(previous - 1).unwrap();
                assert_eq!(reader.samples::<f32>().next().unwrap().unwrap(), 0.25);
            }
        }
        std::fs::remove_file(path).unwrap();
    }

    fn head(path: &Path) -> [u8; 80] {
        use std::io::Read;
        let mut bytes = [0; 80];
        File::open(path).unwrap().read_exact(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn wave64_sizes_include_the_chunk_header_and_skip_padding() {
        let path = std::env::temp_dir().join(format!("wave64-{}.w64", std::process::id()));
        let mut bytes = b"riff\x2e\x91\xcf\x11\xa5\xd6\x28\xdb\x04\xc1\0\0".to_vec();
        bytes.extend(144u64.to_le_bytes());
        let suffix = [0xf3, 0xac, 0xd3, 0x11, 0x8c, 0xd1, 0, 0xc0, 0x4f, 0x8e, 0xdb, 0x8a];
        bytes.extend(b"wave");
        bytes.extend(suffix);
        let mut header = Cursor::new(Vec::new());
        Writer::new(&mut header, spec()).unwrap().finalize().unwrap();
        for (id, body) in [
            (b"junk", &[1u8][..]),
            (b"fmt ", &header.get_ref()[56..72]),
            (b"data", &0.25f32.to_le_bytes()[..]),
        ] {
            bytes.extend(id);
            bytes.extend(suffix);
            bytes.extend((24 + body.len() as u64).to_le_bytes());
            bytes.extend(body);
            bytes.resize(bytes.len().next_multiple_of(8), 0);
        }
        std::fs::write(&path, &bytes).unwrap();
        #[cfg(feature = "load")]
        {
            assert_eq!(crate::decode_bytes(&bytes, Some("w64")).unwrap().channels, [vec![0.25]]);
            assert_eq!(
                crate::load_planar_f32(&path, None, Default::default()).unwrap().channels,
                [vec![0.25]]
            );
        }
        let reader = Reader::open(&path).unwrap();
        assert_eq!(reader.duration(), 1);
        assert_eq!(reader.into_samples::<f32>().next().unwrap().unwrap(), 0.25);
        std::fs::remove_file(path).unwrap();
    }
}
