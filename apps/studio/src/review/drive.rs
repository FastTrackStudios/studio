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

impl Home {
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
        let mut request = client
            .request(method, format!("{base}{path}"))
            .header("X-Forwarded-For", "127.0.0.1")
            .bearer_auth(fs::read_to_string(&self.token)?.trim());
        if let Some(value) = body {
            request = request.json(&value);
        }
        let response = request.send()?;
        if !response.status().is_success() {
            return Err(format!("Drive returned {}", response.status()).into());
        }
        if response.status() == 204 {
            return Ok(Value::Null);
        }
        Ok(serde_json::from_reader(response.take(16 * 1024 * 1024))?)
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
        if !r.path.is_file() || !r.path.canonicalize()?.starts_with(self.inputs.canonicalize()?) {
            return Err("Use a trial render".into());
        }
        let _lock = self.lock()?;
        let mut c = self.catalog()?;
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
        let wav = folder.join("master.wav");
        let mut input = File::open(&r.path)?;
        io::copy(&mut input, &mut File::create_new(&wav)?)?;
        let (rate, length, waveform) = peaks(&wav)?;
        // Restrict the decoder to the validated local WAV. Never allow a
        // playlist, network protocol or embedded artwork to select an input.
        let status = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-n", "-f", "wav", "-protocol_whitelist", "file", "-i"])
            .arg(&wav)
            .args(["-map", "0:a:0", "-map_metadata", "-1", "-c:a", "libmp3lame", "-b:a", "256k"])
            .arg(folder.join("master.mp3"))
            .output()?
            .status;
        if !status.success() {
            return Err("Encoding failed".into());
        }
        let samples = |t: f64| (t * f64::from(rate)).round() as i64;
        let bars: Vec<_> = r
            .bars
            .into_iter()
            .map(|(number, t, beats)| json!({"beats":beats,"number":number,"at":samples(t)}))
            .collect();
        let sections: Vec<_> = r
            .sections
            .into_iter()
            .map(|(name, t)| json!({"name":name,"at":samples(t)}))
            .collect();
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
        self.save(&c)
    }

    pub fn share(&self, rights: Rights, password: String) -> Result<String> {
        let _lock = self.lock()?;
        let mut c = self.catalog()?;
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
        c.grant = Some(g);
        self.save(&c)?;
        Ok(link)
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
