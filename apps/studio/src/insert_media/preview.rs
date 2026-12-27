use super::*;

pub(crate) fn hear(screen: &Screen, path: PathBuf) {
    let Some(hub) = &screen.platform.hub else { return };
    let engine = hub.borrow().engine().clone();
    let generation = engine.audition.stop();
    let mix = screen.project.peek().mixer.master_mix();
    let tempo = screen.project.peek().tempo.clone();
    let rate = engine.audition.rate as usize;
    let work = move || -> Result<(), String> {
        let mut samples = if is_midi(&path) {
            let midi = midi::read(&std::fs::read(path).map_err(|e| e.to_string())?)?;
            let frame =
                |ticks: i64| (tempo.seconds_at(time::Beats(ticks as f64 / midi_item::TICKS_PER_QUARTER as f64)).0 * rate as f64) as usize;
            let mut samples = vec![[0f32; 2]; frame(midi.end()).min(rate * 30)];
            for note in midi.notes.values() {
                let start = frame(note.start);
                let end = frame(note.end()).min(samples.len());
                if start >= end {
                    continue;
                }
                let step = std::f32::consts::TAU * 440. * 2f32.powf((f32::from(note.pitch) - 69.) / 12.) / rate as f32;
                for (i, pair) in samples[start..end].iter_mut().enumerate() {
                    let envelope = (i.min(end - start - i) as f32 / (rate as f32 * 0.005)).min(1.);
                    let sample = (step * i as f32).sin() * envelope * f32::from(note.velocity) / 1024.;
                    pair[0] += sample;
                    pair[1] += sample;
                }
            }
            samples
        } else {
            let mut audio = engine
                .media
                .read(media::MediaId(path.to_string_lossy().into_owned()))
                .map_err(|e| e.to_string())?;
            let channels = audio.channels();
            let hz = audio.rate() as usize;
            if channels == 0 || channels > 256 || hz == 0 || hz > 768000 {
                return Err("Unsupported audio format".into());
            }
            let mut samples = Vec::new();
            let mut buf = vec![0f32; 4096 * channels];
            let mut at = 0;
            while samples.len() < rate * 30 {
                let n = audio.read(at as u64, &mut buf);
                if n == 0 {
                    break;
                }
                while samples.len() * hz / rate < at + n && samples.len() < rate * 30 {
                    let first = (samples.len() * hz / rate - at) * channels;
                    samples.push([buf[first], buf[first + usize::from(channels > 1)]]);
                }
                at += n;
            }
            samples
        };
        for pair in &mut samples {
            pair[0] *= mix.left;
            pair[1] *= mix.right;
        }
        engine.audition.play(generation, samples)
    };
    let mut refused = screen.refused;
    let (tx, rx) = std::sync::mpsc::channel();
    if let Err(e) = std::thread::Builder::new()
        .name("media-preview".into())
        .spawn(move || drop(tx.send(work())))
    {
        refused.set(Some(e.to_string()));
        return;
    }
    spawn(async move {
        loop {
            match rx.try_recv() {
                Ok(Err(why)) => {
                    refused.set(Some(why));
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(40)).await,
                _ => return,
            }
        }
    });
}
