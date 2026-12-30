//! Local review trial. Only metadata goes to Drive. Credentials and the
//! catalogue live outside the registered Home directory.
use mix_review::album::drive::{Manifest, Post, Rights};
use reqwest::{Method, blocking::Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Deserialize)]
pub struct Home {
    pub root: PathBuf,
    pub inputs: PathBuf,
    pub location: String,
    pub space: String,
    pub album: String,
    pub title: String,
    pub artist: Option<String>,
    pub artwork: Option<String>,
    pub token: PathBuf,
    pub catalog: PathBuf,
    #[serde(skip)]
    cache: std::sync::Arc<std::sync::Mutex<Option<(String, String, Value)>>>,
}

#[derive(Clone, PartialEq)]
pub struct Render {
    pub path: PathBuf,
    pub id: String,
    pub title: String,
    pub label: String,
    pub note: String,
    pub start: f64,
    pub bars: Vec<(i32, f64, u32)>,
    pub sections: Vec<(String, f64)>,
    pub lufs: Option<f64>,
}

#[derive(Default, Serialize, Deserialize)]
struct Catalog {
    #[serde(default)]
    local: std::collections::BTreeMap<String, String>,
    songs: Vec<Value>,
    grant: Option<Grant>,
}

#[derive(Serialize, Deserialize)]
struct Grant {
    id: String,
    both: bool,
    songs: Vec<String>,
    lossless: bool,
    comments: bool,
    expires: u64,
}

fn id(s: &str) -> Result<&str> {
    if !(1..=128).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("Invalid ID".into());
    }
    Ok(s)
}

fn source(home: &Home, relative: String, mime: &str) -> Result<Value> {
    let mut file = File::open(home.root.join(&relative))?;
    let mut hash = blake3::Hasher::new();
    let size = io::copy(&mut file, &mut hash)?;
    Ok(json!({"path":relative,"location":home.location,"hash":hash.finalize().to_hex().as_str(),"size":size,"mime":mime}))
}

fn peaks(wav: &Path) -> Result<(u32, u32, Vec<f32>)> {
    let mut reader = hound::WavReader::open(wav)?;
    let spec = reader.spec();
    let length = reader.duration();
    if length == 0 || !(1..=2).contains(&spec.channels) || spec.sample_rate == 0 {
        return Err("Choose a mono or stereo WAV".into());
    }
    let columns = length.min(1024) as usize;
    let mut peaks = vec![0f32; 2 * columns];
    let mut add = |i: usize, x: f32| {
        let at = 2 * (((i / usize::from(spec.channels)) as u64 * columns as u64 / u64::from(length)) as usize).min(columns - 1);
        peaks[at] = peaks[at].min(x.max(-1.));
        peaks[at + 1] = peaks[at + 1].max(x.min(1.));
    };
    match spec.sample_format {
        hound::SampleFormat::Float => {
            for (i, x) in reader.samples::<f32>().enumerate() {
                add(i, x?)
            }
        }
        hound::SampleFormat::Int => {
            let scale = 2f32.powi(i32::from(spec.bits_per_sample) - 1);
            for (i, x) in reader.samples::<i32>().enumerate() {
                add(i, x? as f32 / scale)
            }
        }
    }
    Ok((spec.sample_rate, length, peaks))
}

// Rebuild from the audio samples. Never copy LIST, BEXT, cue labels,
// embedded artwork or unknown chunks into a guest-visible file.
fn audio_only(input: &Path, output: &Path) -> Result<()> {
    let mut reader = hound::WavReader::open(input)?;
    let spec = reader.spec();
    if !(1..=2).contains(&spec.channels) || reader.duration() == 0 {
        return Err("Choose a mono or stereo WAV".into());
    }
    let mut writer = hound::WavWriter::new(std::io::BufWriter::new(File::create_new(output)?), spec)?;
    match spec.sample_format {
        hound::SampleFormat::Float => {
            for sample in reader.samples::<f32>() {
                writer.write_sample(sample?)?;
            }
        }
        hound::SampleFormat::Int => {
            for sample in reader.samples::<i32>() {
                writer.write_sample(sample?)?;
            }
        }
    }
    writer.finalize()?;
    Ok(())
}
impl Home {
    pub fn trial() -> Option<Self> {
        let file = std::env::var_os("SESSION_REVIEW_TRIAL")?;
        serde_json::from_slice(&fs::read(file).ok()?).ok()
    }
    pub fn known_song(&self, root: &Path) -> Result<String> {
        let key = blake3::hash(root.canonicalize()?.as_os_str().as_encoded_bytes())
            .to_hex()
            .to_string();
        self.catalog()?.local.remove(&key).ok_or_else(|| "Not published".into())
    }
    pub fn song_id(&self, root: &Path) -> Result<String> {
        let _lock = self.lock()?;
        let mut c = self.catalog()?;
        // This lookup key stays on the member device and out of songs[].
        let key = blake3::hash(root.canonicalize()?.as_os_str().as_encoded_bytes())
            .to_hex()
            .to_string();
        if let Some(public) = c.local.get(&key) {
            return Ok(public.clone());
        }
        let public = uuid::Uuid::new_v4().simple().to_string();
        c.local.insert(key, public.clone());
        self.save(&c)?;
        Ok(public)
    }

    fn lock(&self) -> Result<File> {
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.catalog.with_extension("lock"))?;
        lock.try_lock()?;
        Ok(lock)
    }

    fn catalog(&self) -> Result<Catalog> {
        match fs::read(&self.catalog) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Catalog::default()),
            Err(e) => Err(e.into()),
        }
    }
    fn save(&self, c: &Catalog) -> Result<()> {
        let path = self.catalog.with_extension(uuid::Uuid::new_v4().to_string());
        let file = File::create_new(&path)?;
        serde_json::to_writer(&file, c)?;
        file.sync_all()?;
        fs::rename(path, &self.catalog)?;
        Ok(())
    }
    fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let base = format!("http://127.0.0.1:4798/studio/api/reviews/{}", id(&self.space)?);
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(15))
            .build()?;
        let polling = method == Method::GET && path.starts_with('/');
        let cached = if polling {
            self.cache
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .filter(|(which, _, _)| which == path)
        } else {
            None
        };
        let mut request = client
            .request(method, format!("{base}{path}"))
            .header("X-Forwarded-For", "127.0.0.1")
            .bearer_auth(fs::read_to_string(&self.token)?.trim());
        if let Some((_, tag, _)) = &cached {
            request = request.header("If-None-Match", tag);
        }
        if let Some(value) = body {
            request = request.json(&value);
        }
        let response = request.send()?;
        if response.status() == 304
            && let Some((_, _, data)) = cached
        {
            return Ok(data);
        }
        if !response.status().is_success() {
            return Err(format!("Drive returned {}", response.status()).into());
        }
        if response.status() == 204 {
            return Ok(Value::Null);
        }
        let tag = response.headers().get("etag").and_then(|h| h.to_str().ok()).map(str::to_owned);
        let value: Value = serde_json::from_reader(response.take(16 * 1024 * 1024))?;
        if polling && let Some(tag) = tag {
            *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((path.into(), tag, value.clone()));
        }
        Ok(value)
    }
    fn selection(&self, c: &Catalog, g: &Grant) -> Result<Value> {
        let mut songs: Vec<_> = c
            .songs
            .iter()
            .filter(|s| g.songs.iter().any(|key| s["id"] == *key))
            .cloned()
            .collect();
        if songs.is_empty() {
            return Err("Publish a mix first".into());
        }
        if !g.lossless {
            for song in &mut songs {
                for version in song["versions"].as_array_mut().ok_or("Missing versions")? {
                    version.as_object_mut().ok_or("Missing version")?.remove("lossless");
                }
            }
        }
        if !g.both {
            for s in &mut songs {
                s["versions"].as_array_mut().ok_or("Missing versions")?.truncate(1);
            }
        }
        let mut body = json!({"album":id(&self.album)?,"title":self.title,"songs":songs,"comments":g.comments});
        if let Some(a) = &self.artist {
            body["artist"] = json!(a);
        }
        if let Some(a) = &self.artwork {
            body["artwork"] = json!(a);
        }
        Ok(body)
    }

    pub fn publish(&self, r: Render) -> Result<()> {
        self.publish_inner(r, None, |catalog| self.save(&catalog))
    }

    pub fn send_mix(&self, r: Render, ready: impl Fn() -> Result<bool>, rights: impl FnOnce() -> Result<Rights>) -> Result<String> {
        self.publish_inner(r, Some(&ready), |catalog| self.share_locked(catalog, rights()?, String::new()))
    }

    fn publish_inner<T>(
        &self,
        r: Render,
        ready: Option<&dyn Fn() -> Result<bool>>,
        finish: impl FnOnce(Catalog) -> Result<T>,
    ) -> Result<T> {
        if !r.path.is_file() || !r.path.canonicalize()?.starts_with(self.inputs.canonicalize()?) {
            return Err("Use a trial render".into());
        }
        let _lock = self.lock()?;
        let mut c = self.catalog()?;
        if ready.is_some() && c.grant.is_some() {
            return Err("End the existing link first".into());
        }
        let version = uuid::Uuid::new_v4().simple().to_string();
        let dir = format!("reviews/{}/{}", id(&r.id)?, version);
        let folder = self.root.join(&dir);
        let root = self.root.canonicalize()?;
        for parent in [root.join("reviews"), root.join("reviews").join(&r.id)] {
            match fs::create_dir(&parent) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
            if parent.canonicalize()? != parent {
                return Err("Outside Home".into());
            }
        }
        fs::create_dir(&folder)?;
        // A phone request has no independent publication. Keep its private
        // outputs only after the link and catalogue are both committed.
        let mut pending = PendingVersion(ready.is_some().then(|| folder.clone()));
        let wav = folder.join("master.wav");
        audio_only(&r.path, &wav)?;
        let (rate, length, waveform) = peaks(&wav)?;
        // Restrict the decoder to the validated local WAV. Never allow a
        // playlist, network protocol or embedded artwork to select an input.
        let mp3 = folder.join("master.mp3");
        let mut encode = Command::new("ffmpeg");
        encode
            .args(["-nostdin", "-v", "error", "-n", "-f", "wav", "-protocol_whitelist", "file", "-i"])
            .arg(&wav)
            .args(["-map", "0:a:0", "-map_metadata", "-1", "-c:a", "libmp3lame", "-b:a", "256k"])
            .arg(&mp3)
            .stderr(std::process::Stdio::null());
        let status = if let Some(ready) = ready {
            // Restart this private encode after recording, without suspending
            // the live engine or leaving a subprocess behind on disconnect.
            'encode: loop {
                while !ready()? {
                    std::thread::park_timeout(Duration::from_millis(200));
                }
                let mut child = encode.spawn()?;
                loop {
                    if let Some(status) = child.try_wait()? {
                        break 'encode status;
                    }
                    let resume = ready();
                    if !matches!(resume, Ok(true)) {
                        let _ = child.kill();
                        child.wait()?;
                        let _ = fs::remove_file(&mp3);
                        resume?;
                        continue 'encode;
                    }
                    std::thread::park_timeout(Duration::from_millis(80));
                }
            }
        } else {
            encode.status()?
        };
        if !status.success() {
            return Err("Encoding failed".into());
        }
        let samples = |t: f64| (t * f64::from(rate)).round() as i64;
        let bars: Vec<_> = r
            .bars
            .into_iter()
            .map(|(number, t, beats)| json!({"beats":beats,"number":number,"at":samples(t)}))
            .collect();
        let mut regions = r.sections;
        regions.sort_by(|a, b| a.1.total_cmp(&b.1));
        let sections: Vec<_> = regions.into_iter().map(|(name, t)| json!({"name":name,"at":samples(t)})).collect();
        let published = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
        let mut mix = json!({"id":version,"label":r.label,"note":r.note,"published":published,"start":samples(r.start),"rate":rate,"length":length,
            "bars":bars,"sections":sections,"waveform":waveform,"source":source(self,format!("{dir}/master.mp3"),"audio/mpeg")?,
            "lossless":source(self,format!("{dir}/master.wav"),"audio/wav")?});
        if let Some(db) = r.lufs.filter(|v| v.is_finite()) {
            mix["lufs"] = json!(db);
        }
        if let Some(song) = c.songs.iter_mut().find(|s| s["id"] == r.id) {
            let versions = song["versions"].as_array_mut().ok_or("Missing versions")?;
            versions.insert(0, mix);
            versions.truncate(2);
        } else {
            c.songs.push(json!({"id":r.id,"title":r.title,"versions":[mix]}));
        }
        if let Some(g) = &c.grant
            && g.songs.contains(&r.id)
        {
            self.call(Method::PUT, &format!("/{}", id(&g.id)?), Some(self.selection(&c, g)?))?;
        }
        let value = finish(c)?;
        pending.0 = None;
        Ok(value)
    }

    pub fn share(&self, rights: Rights, password: String) -> Result<String> {
        if !password.is_empty() && password.chars().count() < 8 {
            return Err("Use at least 8 characters".into());
        }
        let _lock = self.lock()?;
        self.share_locked(self.catalog()?, rights, password)
    }

    fn share_locked(&self, mut c: Catalog, rights: Rights, password: String) -> Result<String> {
        if c.grant.is_some() {
            return Err("End the current link first".into());
        }
        let mut g = Grant {
            id: String::new(),
            songs: rights.songs,
            lossless: rights.lossless,
            both: rights.both,
            comments: rights.comments,
            expires: rights.expires,
        };
        let mut body = self.selection(&c, &g)?;
        body["expires"] = json!(rights.expires);
        if !password.is_empty() {
            body["password"] = json!(password);
        }
        let response = self.call(Method::POST, "", Some(body))?;
        g.id = id(response["id"].as_str().ok_or("Missing grant")?)?.into();
        let link = format!(
            "http://localhost:4799/review/{}/{}#{}",
            self.space,
            g.id,
            response["secret"].as_str().ok_or("Missing key")?
        );
        let revoke = format!("/{}", g.id);
        c.grant = Some(g);
        if let Err(error) = self.save(&c) {
            let _ = self.call(Method::DELETE, &revoke, None);
            return Err(error);
        }
        Ok(link)
    }

    pub fn has_link(&self) -> Result<bool> {
        Ok(self.catalog()?.grant.is_some())
    }
    pub fn other_links(&self) -> Result<Vec<(String, String)>> {
        let list = self.call(Method::GET, &format!("?album={}", id(&self.album)?), None)?;
        let local = self.catalog()?.grant.map(|g| g.id);
        let mut rows = vec![];
        for row in list["reviews"].as_array().ok_or("Missing reviews")? {
            if row["album"] != self.album || row["ended"] != false {
                continue;
            }
            let key = id(row["id"].as_str().ok_or("Missing grant")?)?;
            if local.as_deref() != Some(key) {
                rows.push((
                    key.into(),
                    format!("{} · {}", row["title"].as_str().unwrap_or("Review"), &key[..key.len().min(6)]),
                ));
            }
        }
        Ok(rows)
    }
    pub fn end_other(&self, key: &str) -> Result<()> {
        if !self.other_links()?.iter().any(|(k, _)| k == key) {
            return Err("Unknown link".into());
        }
        self.call(Method::DELETE, &format!("/{}", id(key)?), None)?;
        Ok(())
    }

    pub fn end(&self) -> Result<()> {
        let _lock = self.lock()?;
        let mut c = self.catalog()?;
        let g = c.grant.take().ok_or("Missing link")?;
        self.call(Method::DELETE, &format!("/{}", id(&g.id)?), None)?;
        self.save(&c)
    }

    pub fn reply(&self, post: Post) -> Result<()> {
        let g = self.catalog()?.grant.ok_or("Missing link")?;
        self.call(Method::POST, &format!("/{}/notes", id(&g.id)?), Some(json!(post)))?;
        Ok(())
    }
    pub fn resolve(&self, note: &str, done: bool) -> Result<()> {
        let g = self.catalog()?.grant.ok_or("Missing link")?;
        self.call(
            Method::PUT,
            &format!("/{}/notes/{}", id(&g.id)?, id(note)?),
            Some(json!({"done":done})),
        )?;
        Ok(())
    }

    pub fn read(&self) -> Result<(String, Manifest)> {
        let c = self.catalog()?;
        let mut data = json!({"songs":c.songs,"title":self.title,"artist":self.artist,"artwork":self.artwork,"comments":false,"expires":0,"threads":[]});
        let mut key = String::new();
        if let Some(g) = c.grant {
            let mut member = self.call(Method::GET, &format!("/{}", id(&g.id)?), None)?;
            for song in data["songs"].as_array_mut().ok_or("Missing songs")? {
                let Some(shared) = member["songs"]
                    .as_array()
                    .and_then(|rows| rows.iter().find(|s| s["id"] == song["id"]))
                else {
                    continue;
                };
                for mix in song["versions"].as_array_mut().ok_or("Missing versions")? {
                    if let Some(v) = shared["versions"]
                        .as_array()
                        .and_then(|rows| rows.iter().find(|v| v["id"] == mix["id"]))
                    {
                        mix["changed"] = json!(v["source"]["changed"] == true);
                        mix["lossless"]["changed"] = json!(v["lossless"]["changed"] == true);
                    }
                }
            }
            data["threads"] = member["threads"].take();
            data["comments"] = json!(g.comments);
            data["expires"] = json!(g.expires);
            key = g.id;
        }
        for song in data["songs"].as_array_mut().ok_or("Missing songs")? {
            for mix in song["versions"].as_array_mut().ok_or("Missing versions")? {
                let source = mix["source"].take();
                mix["online"] = json!(true);
                mix["mime"] = source["mime"].clone();
                mix["size"] = source["size"].clone();
                mix["lossless"]["online"] = json!(true);
            }
        }
        Ok((key, serde_json::from_value(data)?))
    }
}

struct PendingVersion(Option<PathBuf>);

impl Drop for PendingVersion {
    fn drop(&mut self) {
        if let Some(folder) = self.0.take() {
            for file in ["master.wav", "master.mp3"] {
                let _ = fs::remove_file(folder.join(file));
            }
            let _ = fs::remove_dir(folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trial_ids_are_single_path_segments() {
        assert!(id("a-Z_89").is_ok());
        for value in ["", "..", "/", "x?y", "x#y", "a%2Fb", &"x".repeat(129)] {
            assert!(id(value).is_err());
        }
    }

    #[test]
    fn current_only_never_changes_the_private_catalog() {
        let home:Home=serde_json::from_value(json!({"root":"home","inputs":"inputs","location":"location","space":"space","album":"album","title":"Record","token":"token","catalog":"catalog"})).unwrap();
        let mut c = Catalog {
            local: Default::default(),
            songs: vec![
                json!({"id":"one","versions":[{"id":"a"},{"id":"b"}]}),
                json!({"id":"two","versions":[{"id":"c","lossless":{"path":"original"}},{"id":"d"}]}),
            ],
            grant: None,
        };
        let mut grant = Grant {
            id: String::new(),
            both: false,
            songs: vec!["two".into()],
            lossless: false,
            comments: false,
            expires: 1,
        };
        let selection = home.selection(&c, &grant).unwrap();
        assert_eq!(selection["songs"], json!([{"id":"two","versions":[{"id":"c"}]}]));
        assert!(selection.get("token").is_none());
        grant.both = true;
        grant.songs.push("one".into());
        grant.lossless = true;
        assert_eq!(home.selection(&c, &grant).unwrap()["songs"], json!(c.songs));
        c.songs.clear();
        assert!(home.selection(&c, &grant).is_err());
    }
}

#[test]
fn wave_keeps_samples_but_drops_private_chunks() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().simple().to_string());
    fs::create_dir(&dir).unwrap();
    let input = dir.join("input.wav");
    let output = dir.join("public.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48000,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let expected = [-8_388_608i32, -1, 0, 23, 8_388_607];
    let mut w = hound::WavWriter::create(&input, spec).unwrap();
    for n in expected {
        w.write_sample(n).unwrap();
    }
    w.finalize().unwrap();
    let mut bytes = fs::read(&input).unwrap();
    bytes.extend_from_slice(b"LIST\x0c\0\0\0INFOprivate!");
    let length = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&length.to_le_bytes());
    fs::write(&input, bytes).unwrap();
    audio_only(&input, &output).unwrap();
    assert!(!fs::read(&output).unwrap().windows(7).any(|w| w == b"private"));
    let mut wave = hound::WavReader::open(&output).unwrap();
    assert_eq!(wave.spec(), spec);
    assert_eq!(wave.samples::<i32>().collect::<std::result::Result<Vec<_>, _>>().unwrap(), expected);
    fs::remove_dir_all(dir).unwrap();
}
