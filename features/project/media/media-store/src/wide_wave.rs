//! RF64/BW64 and Sony Wave64 store the same sample payload as RIFF but
//! locate it with 64-bit lengths. Keep all offsets wide, even on seek.
use media::Frames;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

pub struct WideWave {
    file: File,
    start: u64,
    frames: u64,
    channels: usize,
    rate: u32,
    width: usize,
    float: bool,
    scratch: Vec<u8>,
}

fn bytes<const N: usize>(file: &mut File) -> io::Result<[u8; N]> {
    let mut b = [0; N];
    file.read_exact(&mut b)?;
    Ok(b)
}

impl WideWave {
    pub fn open(path: &Path) -> io::Result<Self> {
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "Invalid 64-bit WAVE header");
        let mut file = File::open(path)?;
        let end = file.metadata()?.len();
        let sony = match &bytes::<4>(&mut file)? {
            b"riff" => {
                file.seek(SeekFrom::Start(24))?;
                if &bytes::<4>(&mut file)? != b"wave" {
                    return Err(bad());
                }
                file.seek(SeekFrom::Start(40))?;
                true
            }
            b"RF64" | b"BW64" => {
                file.seek(SeekFrom::Start(8))?;
                if &bytes::<4>(&mut file)? != b"WAVE" {
                    return Err(bad());
                }
                false
            }
            _ => return Err(bad()),
        };
        let mut format = None;
        let mut long = None;
        loop {
            let id = bytes::<4>(&mut file)?;
            let size = if sony {
                file.seek(SeekFrom::Current(12))?;
                u64::from_le_bytes(bytes(&mut file)?).checked_sub(24).ok_or_else(bad)?
            } else {
                let size = u32::from_le_bytes(bytes(&mut file)?);
                if size == u32::MAX && &id == b"data" {
                    long.ok_or_else(bad)?
                } else {
                    u64::from(size)
                }
            };
            let start = file.stream_position()?;
            if size > end.saturating_sub(start) {
                return Err(bad());
            }
            match &id {
                b"ds64" if !sony && size >= 28 => {
                    file.seek(SeekFrom::Current(8))?;
                    long = Some(u64::from_le_bytes(bytes(&mut file)?));
                }
                b"fmt " if size >= 16 => {
                    let mut tag = u16::from_le_bytes(bytes(&mut file)?);
                    let channels = usize::from(u16::from_le_bytes(bytes(&mut file)?));
                    let rate = u32::from_le_bytes(bytes(&mut file)?);
                    let _average = u32::from_le_bytes(bytes(&mut file)?);
                    let align = usize::from(u16::from_le_bytes(bytes(&mut file)?));
                    let bits = u16::from_le_bytes(bytes(&mut file)?);
                    if tag == 0xfffe && size >= 40 {
                        file.seek(SeekFrom::Current(8))?;
                        tag = u16::from_le_bytes(bytes(&mut file)?);
                    }
                    let width = usize::from(bits / 8);
                    if !matches!((tag, bits), (1, 8 | 16 | 24 | 32) | (3, 32 | 64))
                        || channels == 0
                        || channels > 256
                        || rate == 0
                        || align != channels * width
                    {
                        return Err(bad());
                    }
                    format = Some((channels, rate, width, tag == 3));
                }
                b"data" => {
                    let (channels, rate, width, float) = format.ok_or_else(bad)?;
                    let stride = (channels * width) as u64;
                    if size == 0 || size % stride != 0 {
                        return Err(bad());
                    }
                    return Ok(Self {
                        file,
                        start,
                        frames: size / stride,
                        channels,
                        rate,
                        width,
                        float,
                        scratch: Vec::new(),
                    });
                }
                _ => {}
            }
            let alignment = if sony { 8 } else { 2 };
            file.seek(SeekFrom::Start(start + size.next_multiple_of(alignment)))?;
        }
    }

    pub fn whole(mut self) -> Result<(u32, Vec<Vec<f32>>), String> {
        let mut out = vec![Vec::new(); self.channels];
        let mut block = vec![0.; 4096 * self.channels];
        let mut at = 0;
        while at < self.frames {
            let n = self.read(at, &mut block);
            if n == 0 {
                return Err("Short read in 64-bit WAVE".into());
            }
            for frame in block[..n * self.channels].chunks_exact(self.channels) {
                for (channel, value) in out.iter_mut().zip(frame) {
                    channel.push(*value)
                }
            }
            at += n as u64;
        }
        Ok((self.rate, out))
    }
}
impl Frames for WideWave {
    fn channels(&self) -> usize {
        self.channels
    }
    fn frames(&self) -> u64 {
        self.frames
    }
    fn rate(&self) -> u32 {
        self.rate
    }
    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        let count = self.frames.saturating_sub(from).min((into.len() / self.channels) as u64) as usize;
        if count == 0 {
            return 0;
        }
        let stride = self.channels * self.width;
        self.scratch.resize(count * stride, 0);
        if self.file.seek(SeekFrom::Start(self.start + from * stride as u64)).is_err() || self.file.read_exact(&mut self.scratch).is_err() {
            return 0;
        }
        for (x, b) in into.iter_mut().zip(self.scratch.chunks_exact(self.width)) {
            *x = match (self.float, b.len()) {
                (true, 4) => f32::from_le_bytes(b.try_into().unwrap()),
                (true, 8) => f64::from_le_bytes(b.try_into().unwrap()) as f32,
                (_, 1) => (f32::from(b[0]) - 128.) / 128.,
                (_, 2) => f32::from(i16::from_le_bytes(b.try_into().unwrap())) / 32768.,
                (_, 3) => i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2147483648.,
                (_, 4) => i32::from_le_bytes(b.try_into().unwrap()) as f32 / 2147483648.,
                _ => unreachable!("validated format"),
            };
        }
        count
    }
}

#[test]
fn wide_wave_reads_the_same_frame_whole_and_on_seek() {
    use std::io::Write;
    for sony in [false, true] {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let fmt = b"\x01\0\x01\0\x80\xbb\0\0\0\x77\x01\0\x02\0\x10\0";
        if sony {
            file.write_all(b"riff").unwrap();
            file.write_all(&[0; 20]).unwrap();
            file.write_all(b"wave").unwrap();
            file.write_all(&[0; 12]).unwrap();
            for (id, size, data) in [(b"fmt ", 40u64, fmt.as_slice()), (b"data", 28, &[0, 0, 0, 64])] {
                file.write_all(id).unwrap();
                file.write_all(&[0; 12]).unwrap();
                file.write_all(&size.to_le_bytes()).unwrap();
                file.write_all(data).unwrap();
            }
        } else {
            file.write_all(b"RF64\xff\xff\xff\xffWAVEds64\x1c\0\0\0").unwrap();
            file.write_all(&76u64.to_le_bytes()).unwrap();
            file.write_all(&4u64.to_le_bytes()).unwrap();
            file.write_all(&[0; 12]).unwrap();
            file.write_all(b"fmt \x10\0\0\0").unwrap();
            file.write_all(fmt).unwrap();
            file.write_all(b"data\xff\xff\xff\xff\0\0\0\x40").unwrap();
        }
        let mut source = super::open_file(file.path()).unwrap();
        assert_eq!(source.frames(), 2);
        let mut value = [0.];
        assert_eq!(source.read(1, &mut value), 1);
        assert_eq!(value, [0.5]);
        let (rate, samples) = super::read(file.path()).unwrap();
        assert_eq!(rate, 48000);
        assert_eq!(samples[0], [0., 0.5]);
    }
}
