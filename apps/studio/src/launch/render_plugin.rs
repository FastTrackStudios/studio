//! Print one hosted effect, without opening a song or an audio device.
use audio::Audio;
use effect_making::Rendering;
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use parameters::ParameterId;
use plugin_host::{InstanceAction, PluginHost as _, PluginId, State};
use processor::{Format, Processor, Rig};
use std::{
    io::{BufWriter, Read, Seek, Write},
    path::Path,
};
use time::{Block, SampleRate};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX: u32 = 512;
const USAGE: &str = "session render-plugin --plugin format:id [--state file] [--set parameter=text] input.wav output.wav";

struct Request<'a> {
    plugin: PluginId,
    state: Option<&'a str>,
    settings: Vec<(&'a str, &'a str)>,
    input: &'a str,
    output: &'a str,
}

fn parse(args: &[String]) -> Result<Request<'_>> {
    let mut words = args.iter().map(String::as_str);
    let mut plugin = None;
    let mut state = None;
    let mut settings = Vec::new();
    let mut files = Vec::new();
    while let Some(word) = words.next() {
        match word {
            "--plugin" if plugin.is_none() => plugin = Some(PluginId::parse(words.next().ok_or(USAGE)?)?),
            "--state" if state.is_none() => state = Some(words.next().ok_or(USAGE)?),
            "--set" => settings.push(
                words
                    .next()
                    .and_then(|s| s.split_once('='))
                    .filter(|(key, value)| !key.is_empty() && !value.is_empty())
                    .ok_or(USAGE)?,
            ),
            flag if flag.starts_with('-') => return Err(USAGE.into()),
            path => files.push(path),
        }
    }
    let [input, output] = files[..] else { return Err(USAGE.into()) };
    Ok(Request {
        plugin: plugin.ok_or(USAGE)?,
        state,
        settings,
        input,
        output,
    })
}

pub(super) fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<()> {
    if args == ["--help"] {
        println!("{USAGE}");
        return Ok(());
    }
    let request = parse(args)?;
    let input = WavReader::open(request.input)?;
    let rate = SampleRate::new(input.spec().sample_rate)?;
    let path = Path::new(request.output);
    if path.exists() {
        return Err(format!("{} already exists", path.display()).into());
    }
    let temp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    let config = studio_config::load(env, &crate::library::platform(), &crate::library::read_file)?;
    let hosting = studio_assembly::effects::offline_host(config.plugin_folders);
    let host = &hosting.host;
    let instance = host.instantiate(request.plugin)?;
    let result = (|| -> Result<()> {
        if let Some(path) = request.state {
            host.load_state(instance, State(std::fs::read(path)?))?;
        }
        if !request.settings.is_empty() {
            let params = host.parameters(instance)?;
            for (key, text) in request.settings {
                let mut matches = params.iter().filter(|p| {
                    p.name == key
                        || match &p.id {
                            ParameterId::Number(n) => n.to_string() == key,
                            ParameterId::Name(name) => name == key,
                        }
                });
                let p = matches.next().ok_or_else(|| format!("unknown parameter {key}"))?;
                if matches.next().is_some() {
                    return Err(format!("ambiguous parameter {key}, use its id").into());
                }
                let value = host.text_value(instance, p.id.clone(), text.into())?;
                host.set_value(instance, p.id.clone(), value)?;
            }
        }
        host.execute(InstanceAction::Activate {
            instance,
            rate: rate.hz(),
            max_frames: MAX,
        })?;
        host.execute(InstanceAction::StartProcessing { instance })?;
        let mut sound = (hosting.sound)(instance, rate.hz() as f32, Rendering::Offline)?;
        print_audio(input, BufWriter::new(temp.as_file()), &mut *sound)?;
        drop(sound);
        host.execute(InstanceAction::StopProcessing { instance })?;
        host.execute(InstanceAction::Deactivate { instance })?;
        Ok(())
    })();
    let released = host.release(instance);
    result?;
    released?;
    temp.persist_noclobber(path)?;
    Ok(())
}

fn print_audio(mut input: WavReader<impl Read>, out: impl Write + Seek, sound: &mut dyn Processor) -> Result<()> {
    let spec = input.spec();
    if !matches!(spec.channels, 1 | 2) {
        return Err("expected mono or stereo WAV".into());
    }
    let rate = SampleRate::new(spec.sample_rate)?;
    let mut output = WavWriter::new(
        out,
        WavSpec {
            channels: 2,
            sample_rate: rate.hz(),
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
        },
    )?;
    let mut rig = Rig::new(
        sound,
        &Format {
            channels: 2,
            max_frames: MAX,
            events: 64,
        },
    );
    let latency = u64::from(sound.latency());
    let length = u64::from(input.duration());
    let mut read = || -> Result<f32> {
        Ok(match spec.sample_format {
            SampleFormat::Float => input.samples::<f32>().next().ok_or("short WAV")??,
            SampleFormat::Int => {
                input.samples::<i32>().next().ok_or("short WAV")?? as f32 / 2_f32.powi(i32::from(spec.bits_per_sample) - 1)
            }
        })
    };
    for start in (0..length + latency).step_by(MAX as usize) {
        let frames = (length + latency - start).min(u64::from(MAX)) as u32;
        rig.clear_inputs(frames);
        let audio = rig.input::<Audio>(0).ok_or("no main audio input")?;
        for i in 0..length.saturating_sub(start).min(u64::from(frames)) as usize {
            let left = read()?;
            audio.channel_mut(0)[i] = left;
            audio.channel_mut(1)[i] = if spec.channels == 1 { left } else { read()? };
        }
        rig.run(sound, &Block::new(start, frames, rate));
        let audio = rig.output::<Audio>(0).ok_or("no main audio output")?;
        for i in latency.saturating_sub(start) as usize..frames as usize {
            for c in 0..2 {
                let sample = audio.channel(c)[i];
                if !sample.is_finite() {
                    return Err("non-finite plug-in output".into());
                }
                output.write_sample(sample)?;
            }
        }
    }
    output.finalize()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use processor::{Inputs, Outputs, Port};
    use std::io::Cursor;
    #[test]
    fn state_and_overrides_are_distinct() {
        let args = [
            "--plugin",
            "au:test",
            "--state",
            "preset",
            "--set",
            "Gain=-3 dB",
            "--set",
            "42=on",
            "in",
            "out",
        ]
        .map(String::from);
        let req = parse(&args).unwrap();
        assert_eq!(req.state, Some("preset"));
        assert_eq!(req.settings, [("Gain", "-3 dB"), ("42", "on")]);
        assert!(parse(&args[..9]).is_err());
        assert!(parse(&args[2..]).is_err());
    }

    // Give the real router a private search path without changing the
    // environment of any other test in this process.
    #[cfg(not(target_os = "ios"))]
    #[test]
    fn prints_saved_sliders_then_applies_overrides() {
        const CHILD: &str = "STUDIO_TEST_PRINT_SLIDERS";
        if std::env::var_os(CHILD).is_some() {
            let args = [
                "--plugin",
                "js:balance",
                "--state",
                "preset",
                "--set",
                "Right=0.5",
                "in.wav",
                "out.wav",
            ]
            .map(String::from);
            run(&args, &|_| None).unwrap();
            assert!(run(&args, &|_| None).is_err());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        std::fs::write(
            folder.join("balance.jsfx"),
            "desc:Balance\nslider1:1<0,1,0.01>Left\nslider2:1<0,1,0.01>Right\n@sample\nspl0 *= slider1; spl1 *= slider2;\n",
        )
        .unwrap();
        std::fs::write(folder.join("preset"), State::jsfx("0.25 0.75", &[]).0).unwrap();
        let mut wav = WavWriter::create(
            folder.join("in.wav"),
            WavSpec {
                channels: 1,
                sample_rate: 48000,
                bits_per_sample: 32,
                sample_format: SampleFormat::Float,
            },
        )
        .unwrap();
        for _ in 0..513 {
            wav.write_sample(0.5f32).unwrap();
        }
        wav.finalize().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(folder)
            .env(CHILD, "1")
            .env("HOME", folder)
            .env("XDG_RUNTIME_DIR", folder)
            .env("XDG_CONFIG_HOME", folder)
            .env("XDG_DATA_HOME", folder)
            .env("XDG_CACHE_HOME", folder)
            .env("FTS_JSFX_PATH", folder)
            .arg("launch::render_plugin::tests::prints_saved_sliders_then_applies_overrides")
            .status()
            .unwrap();
        assert!(status.success());
        let mut result = WavReader::open(folder.join("out.wav")).unwrap();
        let samples = result.samples::<f32>().collect::<std::result::Result<Vec<_>, _>>().unwrap();
        assert_eq!(samples, [0.125, 0.25].repeat(513));
    }

    struct Delay([f32; 2]);
    impl Processor for Delay {
        fn name(&self) -> &'static str {
            "delay"
        }
        fn latency(&self) -> u32 {
            1
        }
        fn ports(&self) -> &[Port] {
            const PORTS: [Port; 2] = [Port::input::<Audio>("in"), Port::output::<Audio>("out")];
            &PORTS
        }
        fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
            let input = inputs.get::<Audio>(0).unwrap();
            let output = outputs.get_mut::<Audio>(0).unwrap();
            for i in 0..block.frames as usize {
                for c in 0..2 {
                    output.channel_mut(c)[i] = std::mem::replace(&mut self.0[c], input.channel(c)[i] * 2.);
                }
            }
        }
    }
    #[test]
    fn delay_is_trimmed_and_flushed_across_blocks() {
        for channels in [1, 2] {
            let mut wav = Cursor::new(Vec::new());
            let mut source = WavWriter::new(
                &mut wav,
                WavSpec {
                    channels,
                    sample_rate: 44100,
                    bits_per_sample: 16,
                    sample_format: SampleFormat::Int,
                },
            )
            .unwrap();
            let mut expected = Vec::new();
            for i in 0..515i16 {
                source.write_sample(i).unwrap();
                if channels == 2 {
                    source.write_sample(-i).unwrap()
                }
                expected.extend([f32::from(i) / 16384., f32::from(if channels == 2 { -i } else { i }) / 16384.]);
            }
            source.finalize().unwrap();
            wav.set_position(0);
            let mut result = Cursor::new(Vec::new());
            print_audio(WavReader::new(wav).unwrap(), &mut result, &mut Delay([1.; 2])).unwrap();
            result.set_position(0);
            let mut reader = WavReader::new(result).unwrap();
            assert_eq!(reader.spec().sample_rate, 44100);
            assert_eq!(
                reader.samples::<f32>().collect::<std::result::Result<Vec<_>, _>>().unwrap(),
                expected
            );
        }
    }
}
