//! A phone's meter card, of a channel played on the home computer: two
//! phones' engines joined to a third one by the real line, on this machine
//! alone. What they show is what the home engine measures, and it measures
//! only what somebody looks at.

use std::{
    net::SocketAddr,
    path::Path,
    sync::{Arc, mpsc},
    time::Duration,
};

use audio_item::AudioItem;
use effect_chains::{EffectsAction, Owner};
use home_link::{
    DESK,
    desk::{Desk, Heard},
    home::Home,
};
use home_machine::{
    desk::{Hand, House, News, Offered, Open, Say, project_id},
    effects::{Question, Reading},
    machines::Rights,
    strips::{StripFigures, StripLine, StripPoint, StripReading, StripTap},
};
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey, endpoint::presets};
use item::{ItemAction, ItemId};
use media::{MediaId, MediaPeaks};
use mixer::{Levels, MixerAction, StripId};
use parameters::Address;
use project::ProjectAction;
use render::{Listening as _, Point, ReadTaps, Tap};
use signal::{Block, ChainAction, MAIN};
use track::{Track, TrackAction, TrackId};
use transport::{Transport as _, TransportAction, TransportError, TransportState};

use super::studio_parts;
use crate::{Away, Config, Engine, Output};

const RATE: u32 = 48_000;
const TONE: TrackId = TrackId(1);
const COMPRESSED: TrackId = TrackId(2);

struct TheHouse(Arc<Engine>);

impl House for TheHouse {
    fn projects(&self) -> Vec<Offered> {
        Vec::new()
    }
    fn open(&self, _: u64, _: bool) -> Result<Open, String> {
        Ok(self.open_now())
    }
    fn new_song(&self, _: &str, _: Option<f64>) -> Result<Open, String> {
        Ok(self.open_now())
    }
    fn open_now(&self) -> Open {
        let named = |folder: std::path::PathBuf| (project_id(&folder.display().to_string()), "A song".into());
        Open {
            project: self.0.session_folder().map(named),
            ..Open::default()
        }
    }
    fn make_move(&self, action: TransportAction) -> Result<(), TransportError> {
        self.0.transport.execute(action)
    }
    fn transport(&self) -> (u64, TransportState) {
        (self.0.transport.now(), self.0.transport.sent())
    }
    fn levels(&self) -> (u64, Levels, Vec<(TrackId, Levels)>) {
        (0, Levels::default(), Vec::new())
    }
    fn measure_afresh(&self) {}
    fn save(&self) {}
    fn hand(&self, _: Address, _: Hand) {}
    fn hands_off(&self) {}
    fn peaks(&self, _: &MediaId, _: bool) -> Option<MediaPeaks> {
        None
    }
    fn effects(&self, _: &[u64]) -> Reading {
        Reading::default()
    }
    fn strip(&self, point: StripPoint) -> Box<dyn StripLine> {
        self.0.strip_line(point)
    }
}

struct Line(Desk);

impl Away for Line {
    fn say(&self, say: Say) -> bool {
        self.0.say(say)
    }
    fn look_at(&self, _: &MediaId) {}
    fn look_into(&self, _: Question) {}
}

struct Phone {
    engine: Arc<Engine>,
    /// Open as long as the app is, so what's last said on it gets out.
    _endpoint: Endpoint,
    /// Each reading that comes, once the engine has it.
    came: mpsc::Receiver<()>,
}

impl Phone {
    async fn joins(home: &Endpoint) -> Phone {
        let engine = Arc::new(offline());
        let (up, is_up) = mpsc::channel();
        let (comes, came) = mpsc::channel();
        let hear = {
            let engine = Arc::clone(&engine);
            // The test may be over, with nobody left to tell.
            move |heard| match heard {
                Heard::Up => _ = up.send(()),
                Heard::News(news) => {
                    let strip = matches!(news, News::Strip { .. });
                    engine.home_says(news);
                    if strip {
                        _ = comes.send(());
                    }
                }
                _ => {}
            }
        };
        let own = endpoint().await;
        let there = EndpointAddr::new(home.id()).with_ip_addr(home.bound_sockets()[0]);
        let desk = Desk::open(own.clone(), there, "Phone".into(), Arc::new(hear));
        tokio::task::block_in_place(|| is_up.recv_timeout(Duration::from_secs(20))).expect("home answers");
        engine.go_elsewhere(Arc::new(Line(desk)));
        Phone {
            engine,
            _endpoint: own,
            came,
        }
    }

    /// What the card shows once `wanted` is so of it.
    #[track_caller]
    fn shows(&self, line: &mut dyn StripLine, wanted: impl Fn(&StripReading) -> bool) -> StripReading {
        let until = std::time::Instant::now() + Duration::from_secs(20);
        tokio::task::block_in_place(|| {
            loop {
                self.came.recv_timeout(Duration::from_secs(20)).expect("home measures it");
                let reading = line.read();
                if wanted(&reading) {
                    return reading;
                }
                assert!(std::time::Instant::now() < until, "still {reading:?}");
            }
        })
    }

    #[track_caller]
    fn figures(&self, line: &mut dyn StripLine) -> StripFigures {
        self.shows(line, |reading| matches!(reading.figures, Ok(Some(_))))
            .figures
            .unwrap()
            .unwrap()
    }
}

fn offline() -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine
}

async fn endpoint() -> Endpoint {
    Endpoint::builder(presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .secret_key(SecretKey::generate())
        .alpns(vec![DESK.to_vec()])
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0".parse::<SocketAddr>().unwrap())
        .unwrap()
        .bind()
        .await
        .unwrap()
}

/// Two tracks of a full-scale sine: one with its fader at -6 dB, one
/// through a compressor.
fn a_song(engine: &Engine, folder: &Path) {
    let path = folder.join("sine.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for n in 0..4 * RATE {
        writer
            .write_sample((f64::from(n) / 48.0 * std::f64::consts::TAU).sin() as f32)
            .unwrap();
    }
    writer.finalize().unwrap();
    let does = |action: ProjectAction| project::Project::execute(&*engine.project, action).unwrap();
    for (track, name) in [(TONE, "Tone"), (COMPRESSED, "Compressed")] {
        does(
            TrackAction::AddTrack {
                track: Track::new(track, name),
            }
            .into(),
        );
        let item = AudioItem::new(path.display().to_string()).item(ItemId(track.0), track, 0.0, 4.0);
        does(ItemAction::AddItem { item }.into());
    }
    does(
        MixerAction::SetVolume {
            id: StripId::Track(TONE),
            gain: 0.5,
        }
        .into(),
    );
    let compressor = plugin_host::PluginId::parse("fts:comp").unwrap();
    let action = ChainAction::AddBlock {
        layer: MAIN.into(),
        block: Block::new("20", signal::BlockKind::from_processor(&compressor, String::new())),
        at: None,
    };
    does(ProjectAction::Effects(EffectsAction {
        owner: Owner::Track(COMPRESSED),
        action,
    }));
    engine.wait_for_media();
    // As one that's running has: offline the changes wait for a block, and a
    // full queue would leave the taps out.
    engine.render_wav(512).unwrap();
}

/// The points home has tapped, once they're `wanted`.
#[track_caller]
fn tapped(home: &Engine, wanted: &[(TrackId, Tap)]) {
    let open = || {
        let read = home.listening.read_live_taps(ReadTaps {
            point: None,
            seconds: Some(0.0),
        });
        read.into_iter().map(|tap| tap.state.tap.point).collect::<Vec<Point>>()
    };
    let points: Vec<Point> = wanted
        .iter()
        .map(|(track, at)| Point {
            track: *track,
            at: at.clone(),
        })
        .collect();
    let until = std::time::Instant::now() + Duration::from_secs(20);
    tokio::task::block_in_place(|| {
        loop {
            let now = open();
            if now.len() == points.len() && points.iter().all(|point| now.contains(point)) {
                return;
            }
            assert!(std::time::Instant::now() < until, "tapped {now:?}, not {points:?}");
            std::thread::yield_now();
        }
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_shows_what_the_home_engine_measures_while_its_card_is_open() {
    let folder = tempfile::tempdir().unwrap();
    let home = Arc::new(offline());
    home.new_session(&folder.path().join("One")).unwrap();
    a_song(&home, folder.path());
    let at_home = endpoint().await;
    let answers = Home::new(
        Arc::new(TheHouse(Arc::clone(&home))),
        Arc::new(|_| Rights::OWN),
        Arc::new(|_, _| {}),
    );
    let answering = tokio::spawn({
        let at_home = at_home.clone();
        async move {
            while let Some(incoming) = at_home.accept().await {
                let answers = answers.clone();
                tokio::spawn(async move {
                    if let Ok(connection) = incoming.await {
                        answers.answer(connection).await;
                    }
                });
            }
        }
    });
    let (a, b) = (Phone::joins(&at_home).await, Phone::joins(&at_home).await);
    tapped(&home, &[]);
    let card = |phone: &Phone, track, tap| phone.engine.strip_line(StripPoint { track, tap });
    let near = |got: f64, wanted: f64| assert!((got - wanted).abs() < 0.05, "{got}, not {wanted}");

    let mut input = card(&a, TONE, StripTap::Input);
    let mut post = card(&b, TONE, StripTap::PostFader);
    tapped(&home, &[(TONE, Tap::Input), (TONE, Tap::PostFader)]);
    home.transport.execute(TransportAction::Play).unwrap();
    home.render_wav(RATE.into()).unwrap();
    let (at_input, at_post) = (a.figures(&mut *input), b.figures(&mut *post));
    near(at_input.true_peak_dbtp - at_post.true_peak_dbtp, 6.02);
    near(at_input.integrated_lufs - at_post.integrated_lufs, 6.02);
    near(at_input.crest_db, 3.01);
    // To the last digit what a card at home shows.
    let mut there = home.strip_line(StripPoint {
        track: TONE,
        tap: StripTap::PostFader,
    });
    assert_eq!(there.read().figures, Ok(Some(at_post)));
    assert_eq!(there.read().reduction_db, None, "the channel has no compressor");
    drop(there);

    // Another channel and another tap: only that one is measured then.
    drop(input);
    let mut input = card(&a, COMPRESSED, StripTap::PreFader);
    tapped(&home, &[(COMPRESSED, Tap::PostFx), (TONE, Tap::PostFader)]);
    home.render_wav(RATE.into()).unwrap();
    let shown = a.shows(&mut *input, |reading| {
        matches!(reading.figures, Ok(Some(_))) && reading.reduction_db.is_some_and(|db| db > 0.5)
    });
    assert_eq!(shown.reduction_db, home.strip_reduction(COMPRESSED));

    // Both at one point: the one that opened it leaves, the other goes on.
    drop(input);
    let mut beside = card(&a, TONE, StripTap::PostFader);
    a.figures(&mut *beside);
    drop(post);
    a.shows(&mut *beside, |reading| reading.figures == Ok(None));
    tapped(&home, &[(TONE, Tap::PostFader)]);
    home.render_wav(u64::from(RATE) / 2).unwrap();
    near(a.figures(&mut *beside).true_peak_dbtp, at_post.true_peak_dbtp);

    // Another song is opened there under the card.
    home.new_session(&folder.path().join("Two")).unwrap();
    tapped(&home, &[]);
    drop(beside);

    // The same number is a track of the new song too, and the line drops.
    a_song(&home, folder.path());
    let _open = card(&b, TONE, StripTap::Input);
    tapped(&home, &[(TONE, Tap::Input)]);
    b.engine.come_home();
    tapped(&home, &[]);
    answering.abort();
}
