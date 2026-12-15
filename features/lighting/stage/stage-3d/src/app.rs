//! The one place that owns a `bevy::App`.
//!
//! Two entry points over one `VizPlugin`: `run_windowed` opens a window
//! and presents frames until the operator closes it, and `run_snapshot`
//! renders a fixed number of frames into an offscreen image, writes a PNG
//! and returns. The scene, the systems and the resources are identical —
//! only the render target and who drives the loop differ.
//!
//! The snapshot path follows Bevy's own `externally_driven_headless_
//! renderer` example: no window, no winit, the update loop pumped by
//! hand, and the device polled after each frame so the capture has
//! actually happened before the next one is asked for.
//!
//! Ported from old Studio's `ignition-viz` (`src/app.rs`) as a viewer: what
//! lights the rig is the DMX it is given ([`Input`]), never a show it plays.

use crate::gdtf_geometry::GdtfLibrary;
use crate::spawn::{
    DmxRes, GdtfLibraryRes, LiveDmx, VenueRes, VizSettings, apply_ambient, resolve_live_dmx,
    spawn_venue, update_beams, update_fixture_bodies, update_live_fixtures,
};
use crate::view::ViewPreset;
use crate::{DmxUniverses, Venue};
#[cfg(not(target_arch = "wasm32"))]
use crate::dmx;
use bevy::app::SubApps;
use bevy::asset::{AssetPlugin, RenderAssetUsages};
use bevy::camera::{Hdr, RenderTarget};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::image::Image;
use bevy::post_process::auto_exposure::{AutoExposure, AutoExposureCompensationCurve};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::render_resource::{
    Extent3d, PollType, TextureDimension, TextureFormat, TextureUsages,
};
use bevy::render::renderer::RenderDevice;
#[cfg(not(target_arch = "wasm32"))]
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;

/// Where the frames that light the rig come from.
#[derive(Clone, Debug)]
pub struct Input {
    /// sACN universes `1..=max_universe` are listened to; Art-Net port
    /// addresses map back to the venue's universes by its `dmx` block.
    pub max_universe: u16,
    /// The UDP port the sACN listener binds (`dmx::SACN_PORT`, 5568, by
    /// default).
    pub sacn_port: u16,
    /// The UDP port the Art-Net listener binds (`dmx::ARTNET_PORT`, 6454,
    /// by default).
    pub artnet_port: u16,
    /// One frame given instead of the wire (`--frame`: a show's moment
    /// rendered offline): its universes' levels; nothing is listened to.
    pub frame: Option<Vec<(u16, Vec<u8>)>>,
}

/// Everything the CLI can set. A plain struct, so `main.rs` stays
/// argument parsing and nothing else.
#[derive(Clone)]
pub struct VizConfig {
    pub venue: Venue,
    pub view: ViewPreset,
    pub width: u32,
    pub height: u32,
    pub haze: f32,
    pub ambient: f32,
    /// Whether to draw the props layer (people, drum kit, speakers,
    /// mics).
    pub show_props: bool,
    /// An explicit eye/target pair, overriding `view`'s framing. What
    /// `--eye`/`--look` set, for inspecting one corner of the room.
    pub camera: Option<(Vec3, Vec3)>,
    /// The view's height (degrees) for that eye/target pair, over the
    /// view preset's (a framed still's own).
    pub camera_fov: Option<f32>,
    /// The venue's camera presets, slots and setups — see `camera.rs`.
    /// Loaded from `cameras.json` by whoever loads the venue; the three
    /// auto-framed views when there is no file.
    pub cameras: crate::camera::Cameras,
    /// Start on this preset, by name — `--camera <preset>`. Overrides
    /// `view` and `camera` when it names one.
    pub camera_preset: Option<String>,
    /// Room objects to leave out — see `VizSettings::exclude`.
    pub exclude: Vec<String>,
    /// Exposure offset in stops on top of `STAGE_EV100` — see
    /// `stage_exposure`. `0.0` is the calibrated stage camera; `+1`
    /// doubles the picture, `-1` halves it.
    pub exposure: f32,
    /// Whether the camera's exposure follows the frame like an eye —
    /// see `auto_exposure`. Off by default; `--auto-exposure on`. Bevy's
    /// auto exposure (`compute_histogram`, the "auto_exposure" pass, at
    /// bevy 948cc82) writes past its buffer on Apple's GPU every frame:
    /// Metal's shader validation reports the stores, and on airlock's M4
    /// they faulted the GPU into a hang that only a reboot cleared, twice
    /// (2026-12-03). Off, validation reports nothing through a whole show.
    pub auto_exposure: bool,
    /// The look applied after tonemapping — see `Grade`.
    pub grade: Grade,
    /// What the venue's screens display (a still under `assets_dir`).
    pub screen_content: Option<String>,
    /// Per-canvas stills — `--canvas main=screens/logo.png`.
    pub canvas_content: std::collections::HashMap<String, String>,
    /// Where each canvas's crop is centred in its source, 0..=1; see
    /// `VizSettings::canvas_focus`.
    pub canvas_focus: std::collections::HashMap<String, f32>,
    /// Root directory the asset server loads from.
    pub assets_dir: String,
    /// Render one frame to this path and exit, instead of opening a
    /// window.
    pub snapshot: Option<PathBuf>,
    /// How many frames to run before capturing. Bevy's first frames
    /// upload assets and warm pipelines; grabbing frame 0 catches a
    /// half-built scene.
    pub settle_frames: u32,
    /// How long a still waits for the first frame on the wire.
    pub wait: std::time::Duration,
    /// How much GPU to spend per pixel — see `RenderQuality`.
    pub quality: RenderQuality,
    /// Whether a lit fixture's housing glows its own colour — see
    /// `VizSettings::body_glow`. Off by default: the real fixtures are
    /// black.
    pub body_glow: bool,
    /// The venue's folder: where a view saved by hand is written
    /// (`cameras.json`). `None`: nowhere.
    pub venue_dir: Option<PathBuf>,
}

/// The viewer's own assets (the fixture meshes it draws when a type has
/// no GDTF model), in this crate. `--assets` points elsewhere, e.g. at old
/// Studio's `crates/studio-connect/views/lighting/viz/assets` for the
/// people, props and screen stills.
#[must_use]
pub fn default_assets_dir() -> String {
    // In an installed app: `<program's folder>/../Resources/visualizer-3d-assets`
    // (macOS's Contents/Resources) or `../lib/Studio/visualizer-3d-assets`
    // (Linux's /usr/lib/Studio), when it is there; else the checkout's.
    let folder = std::env::current_exe().ok().and_then(|exe| exe.canonicalize().ok()).and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
    let bundled = ["../Resources/visualizer-3d-assets", "../lib/Studio/visualizer-3d-assets"]
        .into_iter()
        .filter_map(|inside| folder.as_ref().map(|folder| folder.join(inside)))
        .find(|candidate| candidate.is_dir());
    bundled.map_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/assets").to_string(), |folder| folder.to_string_lossy().into_owned())
}

impl VizConfig {
    /// A config for a headless host — the tests — with the CLI's defaults
    /// and the live quality.
    #[must_use]
    pub fn headless(venue: Venue, width: u32, height: u32) -> Self {
        Self {
            quality: RenderQuality::live(),
            venue,
            view: ViewPreset::House,
            width,
            height,
            haze: 0.6,
            ambient: 0.15,
            snapshot: None,
            settle_frames: 20,
            wait: std::time::Duration::from_secs(10),
            show_props: true,
            camera: None,
            camera_fov: None,
            cameras: crate::camera::Cameras::default(),
            camera_preset: None,
            exclude: Vec::new(),
            exposure: 0.0,
            auto_exposure: false,
            grade: Grade::Neutral,
            screen_content: None,
            canvas_content: std::collections::HashMap::default(),
            canvas_focus: std::collections::HashMap::default(),
            assets_dir: default_assets_dir(),
            body_glow: false,
            venue_dir: None,
        }
    }
}

/// The per-pixel cost dials: what a still can afford and a live view
/// cannot.
///
/// The volumetric pass raymarches every pixel `fog_steps` times, and
/// MSAA multiplies every fragment by its sample count. Together they
/// were most of the frame in the studio, where the picture has to
/// arrive every 8 ms; a snapshot has all day and keeps the old numbers
/// so stills do not change.
/// The quality ladder, coarsest first.
///
/// One name for a whole set of dials, because the dials are not
/// independent and an operator should not have to know that. The two
/// that matter are the raymarch's step count and how many pixels the
/// haze camera may have, and they trade against exactly one thing: a
/// mover's shaft staying a solid cone rather than breaking into a
/// string of dots. Everything else — the reflections, the occlusion,
/// the anti-aliasing — is worth a couple of frames a second between
/// them and is switched with the tier rather than argued about.
///
/// Measured on the benchmark cue at 5120x1440, rig lit, effects
/// running, screens playing — `just profile-bench`. The numbers are in
/// `docs/ops/profiling.md`, and they are a reference GPU's, not a
/// promise.
// r[impl viz.quality-presets]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preset {
    /// Whatever it takes. The shafts *will* break into dots and the
    /// room will be flat — this is for a laptop on a bus, or for
    /// finding out whether a stutter is the GPU at all.
    Potato,
    /// A thin picture that still reads as lighting: solid-ish shafts,
    /// no reflections, no occlusion.
    Low,
    /// The default, and what the studio has always rendered: the fewest
    /// steps that keep every shaft solid, a haze camera bounded by a
    /// pixel budget, and the whole post chain.
    #[default]
    Medium,
    /// A finer march and twice the haze pixels, for a machine with room
    /// to spare.
    High,
    /// As close to a still as a live view gets — the haze marched on
    /// the camera itself, at full size.
    Ultra,
}

impl Preset {
    /// `IGNITION_QUALITY`, or [`Preset::Medium`].
    ///
    /// An unknown name is a warning and the default rather than an
    /// error: a typo in an environment variable should not stop a show
    /// from opening.
    #[must_use]
    pub fn from_env() -> Self {
        let Ok(name) = std::env::var("IGNITION_QUALITY") else {
            return Self::default();
        };
        Self::parse(&name).unwrap_or_else(|| {
            tracing::warn!(
                name,
                "viz: no such quality preset; using medium (potato, low, medium, high, ultra)"
            );
            Self::default()
        })
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "potato" => Some(Self::Potato),
            "low" => Some(Self::Low),
            "medium" | "med" => Some(Self::Medium),
            "high" => Some(Self::High),
            "ultra" => Some(Self::Ultra),
            _ => None,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Potato => "potato",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Ultra => "ultra",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each bool gates one independent GPU feature (TAA, SSR, SSAO, deferred, DOF, …), \
              set individually by a quality preset or its matching IGNITION_* override; they are \
              not a state machine and pairing them into enums would not change what any of them do"
)]
pub struct RenderQuality {
    /// `VolumetricFog::step_count`.
    pub fog_steps: u32,
    /// How many pixels the haze camera may have when `fog_scale` is 0.
    ///
    /// Unused while every tier marches on the camera itself — see
    /// `fog_scale` — and kept because that is the dial the reduced path
    /// is bounded by, and it is coming back.
    ///
    /// A budget rather than a divisor, because a divisor means
    /// something different on every viewport: the fog's cost is this
    /// times the step count, so this is the number that fixes the
    /// haze's share of the frame whatever the window is doing. See
    /// `haze::haze_scale`.
    pub haze_pixels: u32,
    /// The froxel grid's shape, when the froxel path is running.
    ///
    /// Width is what a beam's *sharpness* costs: the grid is sampled
    /// trilinearly, so a tile covering sixteen screen pixels gives a
    /// beam a sixteen-pixel edge. Depth is what its *continuity*
    /// costs, and `froxel_samples` buys that far more cheaply — which
    /// is why the ladder below spends its budget sideways.
    ///
    /// The grid is what resolves a beam, so this is that path's
    /// equivalent of `fog_steps` and `haze_pixels` together — and it
    /// is far cheaper than either. At 5120x1440 on the benchmark cue
    /// the whole pass costs 0.22 ms at 160x90x64 and 1.5 ms at
    /// 320x180x192, against 18 ms a frame for the march it replaces.
    pub froxel_grid: (u32, u32, u32),
    /// Points lit per froxel. One leans on the temporal blend alone,
    /// which needs frames a still does not have; more resolves a thin
    /// beam within the frame itself.
    pub froxel_samples: u32,
    /// How much of last frame's froxel grid survives into this one, as
    /// a percentage — a whole number so the ladder stays comparable.
    ///
    /// The other half of resolving a beam thinner than a froxel, and
    /// the half that costs nothing. Too much smears behind a moving
    /// mover, so a tier that already pays for samples can afford less
    /// of it.
    pub froxel_history_pct: u32,
    /// Whether the camera multisamples. Bloom and fog blur beam edges
    /// enough that turning it off is hard to see and easy to measure.
    pub msaa: bool,
    /// The haze is marched at `1/fog_scale` of the picture's size — see
    /// `haze.rs`. `1` marches it on the camera itself, at full size, as
    /// Bevy ships volumetric fog; `0` picks the scale from the
    /// picture's size so a separate haze camera stays within
    /// `haze::HAZE_PIXEL_BUDGET` pixels whatever the viewport.
    ///
    /// **Every tier is `1`.** The reduced haze camera is roughly four
    /// times cheaper and is the reason the ladder has a pixel budget at
    /// all, but it is wrong in two ways that a single viewport cannot
    /// show. Its composite quad sits on the default render layer, so
    /// with two panes up each camera draws the *other* camera's haze
    /// over its own picture — a person occluding a shaft in the
    /// Visualizer punches a hole in the Programme pane's fog, from the
    /// wrong viewpoint. And the occluders it marches against are twin
    /// meshes on their own layer, which is a second copy of every
    /// moving thing in the room to keep in step.
    ///
    /// `IGNITION_FOG_SCALE=0` restores it, per viewport, for measuring.
    /// It should not go back on the ladder until the composite is
    /// confined to the camera that owns it.
    pub fog_scale: u32,
    /// Temporal anti-aliasing on the camera. Needs `msaa` off. Beyond
    /// the edges, it is what averages the haze's per-frame jitter into
    /// a smooth cone.
    pub taa: bool,
    /// Screen-space reflections: the wet-look deck mirrors the rig
    /// standing on it. Marches against the deferred prepasses, which
    /// `deferred` is what actually asks for.
    pub ssr: bool,
    /// Whether the camera runs the depth and deferred prepasses.
    ///
    /// Separate from `ssr` because the venue's deck is a *deferred*
    /// material: without these passes it does not render, reflections
    /// or no reflections. A camera that wants a cheap picture of the
    /// room still needs the room.
    pub deferred: bool,
    /// Screen-space ambient occlusion: contact shadow where the risers
    /// meet the deck and the people stand on it.
    pub ssao: bool,
    /// Depth of field, focused on the stage centre. Stills and exports
    /// only: a blurred house is a photograph, not an operator's view.
    pub dof: bool,
    /// Whether the auto exposure lands on its level in one frame. A
    /// still has no half-second to adapt in; a live view adapts at an
    /// eye's pace.
    pub instant_adaptation: bool,
    /// Whether this tier pays [`NARROW_BEAM_FOG_STEPS`] when the rig in
    /// front of it cuts a narrow shaft — see [`RenderQuality::for_rig`].
    ///
    /// A still can afford 256 steps and a live viewport cannot, and
    /// that is the whole of it. This used to be inferred from
    /// `fog_scale == 1`, which meant the same thing only for as long as
    /// a still was the only thing marching at full size: the moment
    /// every tier did, the whole ladder quietly inherited a still's
    /// step count and the studio ran at nine frames a second.
    pub fine_for_narrow_shafts: bool,
    /// How many spill lights may carry a shadow map — see
    /// `budget::shadow_budget`. Every tier spends [`SHADOW_BUDGET`]
    /// (`IGNITION_SHADOW_BUDGET` over it); a phone's picture spends none
    /// (`budget::Spend::Phone`).
    ///
    /// [`SHADOW_BUDGET`]: crate::budget::SHADOW_BUDGET
    pub shadow_maps: usize,
}

impl RenderQuality {
    /// What a headless still renders at: the quality every existing
    /// snapshot was made with.
    // r[impl viz.post-processing] - a still pays for everything
    pub const STILL: Self = Self {
        fog_steps: 192,
        // A still has all the time in the world for a narrow shaft.
        fine_for_narrow_shafts: true,
        froxel_samples: 4,
        froxel_history_pct: 85,
        froxel_grid: (640, 360, 128),
        deferred: true,
        // Unused at `fog_scale: 1`, which marches on the camera itself.
        haze_pixels: crate::haze::HAZE_PIXEL_BUDGET,
        // Off since the deferred deck and SSAO do not multisample; TAA
        // over the settle frames takes the edges instead.
        msaa: false,
        fog_scale: 1,
        taa: true,
        ssr: true,
        ssao: true,
        dof: true,
        instant_adaptation: true,
        shadow_maps: crate::budget::SHADOW_BUDGET,
    };

    /// What a *second* view of the same room costs.
    ///
    /// The Programme pane and a canvas source are previews: a small
    /// picture of the scene the operator is already looking at. They
    /// rendered with the viewport's own dials, so each paid for
    /// screen-space reflections and ambient occlusion over a picture
    /// nobody inspects — and both are full-screen passes over their own
    /// target, so a small pane still pays a real share.
    ///
    /// What stays is as deliberate as what goes. `deferred` stays,
    /// because the deck is a deferred material and a preview without
    /// the room in it is not a preview — dropping it with `ssr` is
    /// exactly the mistake this exists to make impossible. Temporal
    /// anti-aliasing stays, because it is what averages the haze's
    /// per-frame jitter into a solid shaft, and beads on the Programme
    /// pane would be worse than reflections missing from it. The march
    /// stays too: the haze budget is already shared across cameras, so
    /// a preview's share shrinks without its quality being singled out.
    // r[impl viz.performance-budget] - a preview is not the viewport
    #[must_use]
    pub const fn preview(self) -> Self {
        Self {
            ssr: false,
            ssao: false,
            dof: false,
            deferred: true,
            ..self
        }
    }

    /// The dials for one rung of the ladder.
    ///
    /// What carries it is `fog_steps`: the raymarch costs that times
    /// the picture's pixels times the number of lights in the fog.
    /// `haze_pixels` used to carry the other half, by marching the fog
    /// on a smaller camera of its own, and every tier now marches on
    /// the camera itself instead — see `fog_scale` for what that path
    /// got wrong with more than one pane up. The tiers below are
    /// therefore steps-only for the moment, and each one costs more
    /// than it did.
    // r[impl viz.quality-presets]
    #[must_use]
    pub const fn preset(preset: Preset) -> Self {
        // Every tier below shares these: MSAA off (the deferred deck and
        // SSAO do not multisample), no depth of field (a blurred house
        // is a photograph, not an operator's view), and an eye's pace
        // for the exposure rather than a still's instant.
        let base = Self {
            msaa: false,
            dof: false,
            instant_adaptation: false,
            // No live tier takes the narrow-shaft raise. It is 256
            // steps at the picture's own size — twelve frames a second
            // at a studio pane, measured — and a rig with one beam
            // fixture in it is an ordinary rig, so this would be the
            // ordinary case. A dotted beam beats a slideshow; a still
            // still marches finely, where the time is free.
            fine_for_narrow_shafts: false,
            ..Self::STILL
        };
        match preset {
            // Enough steps to say there is a beam. It will dot; that
            // is the deal — and it dots harder now that the march is
            // at the picture's own size with no small buffer to hide
            // the spacing.
            Preset::Potato => Self {
                froxel_history_pct: 94,
                froxel_samples: 1,
                froxel_grid: (200, 112, 64),
                fog_steps: 12,
                haze_pixels: 160 * 240,
                fog_scale: 1,
                taa: false,
                ssr: false,
                ssao: false,
                ..base
            },
            Preset::Low => Self {
                froxel_history_pct: 92,
                froxel_samples: 2,
                froxel_grid: (280, 158, 80),
                fog_steps: 20,
                haze_pixels: 320 * 480,
                fog_scale: 1,
                taa: true,
                ssr: false,
                ssao: false,
                ..base
            },
            // 128, and it went to 96 for a while on the strength of a
            // comparison that did not cover the worst case.
            //
            // The rule is unchanged: the fewest steps that keep every
            // shaft a solid shaft rather than a string of beads. What
            // moved was the evidence. Sizing the dither properly
            // (`haze::fog_jitter_for`) made 96 look identical to 128 on
            // the beams that were compared — and those were all
            // diagonal.
            //
            // A beam pointing *straight up*, seen from the house, is
            // the case that decides this, and it is the one that was
            // not looked at. The camera ray crosses such a beam's
            // width rather than running along its length: over a
            // thirty-metre room a 96-step march is a step every 0.31 m,
            // so a beam a couple of decimetres across collects one
            // sample or none, and comes out as beads. At 128 the step
            // is 0.23 m and it holds.
            //
            // So the number goes back, and the eight frames a second it
            // was worth go with it. A quality dial justified against
            // the wrong picture is not justified.
            Preset::Medium => Self {
                froxel_history_pct: 90,
                froxel_samples: 2,
                froxel_grid: (360, 203, 96),
                fog_steps: 32,
                // The full budget — dormant while the march is on the
                // camera itself, and recorded because the reasoning
                // still holds for the day it comes back.
                //
                // Halving it is worth about ten per cent — 110 fps to
                // 124 on the benchmark cue — and it is available as
                // `IGNITION_HAZE_PIXELS=307200` for anyone who wants
                // it. It is not the default because of an artifact
                // that predates all of this: the fade at a wide beam's
                // far end carries a faint diamond lattice, which is the
                // raymarch's own noise pattern surviving the stretch,
                // and a coarser haze camera magnifies it. Halving the
                // budget does not create the lattice, it enlarges it,
                // and enlarging a defect is not a default.
                //
                // The lattice is the next real piece of work here — see
                // docs/ops/profiling.md. Fix it and this halves.
                haze_pixels: crate::haze::HAZE_PIXEL_BUDGET,
                fog_scale: 1,
                taa: true,
                ssr: true,
                ssao: true,
                ..base
            },
            Preset::High => Self {
                froxel_history_pct: 88,
                froxel_samples: 2,
                froxel_grid: (440, 248, 96),
                fog_steps: 48,
                haze_pixels: crate::haze::HAZE_PIXEL_BUDGET * 2,
                fog_scale: 1,
                taa: true,
                ssr: true,
                ssao: true,
                ..base
            },
            // The tier the others have now joined: marched on the
            // camera itself, at the picture's own size, with `for_rig`
            // free to raise the count for a narrow shaft.
            Preset::Ultra => Self {
                froxel_history_pct: 85,
                froxel_samples: 3,
                froxel_grid: (560, 315, 96),
                // The tier that spends everything a *live* view can
                // spend, which is not the same as everything. At 128
                // this was eighteen frames a second at a studio pane's
                // size, and at 128 with the narrow-shaft raise on top
                // it was eleven — a tier an operator can select and
                // find the studio unusable is not a quality setting.
                fog_steps: 64,
                haze_pixels: crate::haze::HAZE_PIXEL_BUDGET * 2,
                fog_scale: 1,
                taa: true,
                ssr: true,
                ssao: true,
                ..base
            },
        }
    }

    /// What a window or the studio renders at: a preset from
    /// `IGNITION_QUALITY`, with each dial still overridable on its own.
    ///
    /// The per-dial variables outrank the preset deliberately. A tier
    /// is for choosing a picture; `IGNITION_FOG_STEPS=96` is for
    /// finding out what a step costs on *this* GPU, and that is a
    /// different job that should not need a new tier invented for it.
    pub fn live() -> Self {
        let preset = Preset::from_env();
        let quality = Self::preset(preset);
        let number = |name: &str, fallback: u32| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.trim().parse::<u32>().ok())
                .filter(|n| *n > 0)
                .unwrap_or(fallback)
        };
        // `IGNITION_TAA`, `IGNITION_SSR`, `IGNITION_SSAO` = 0 switch one
        // off, for measuring what each costs on a given GPU.
        let switch = |name: &str, fallback: bool| {
            std::env::var(name)
                .ok()
                .map_or(fallback, |v| v.trim() != "0")
        };
        // r[impl viz.post-processing] - the live picture keeps what fits the budget
        let live = Self {
            fog_steps: number("IGNITION_FOG_STEPS", quality.fog_steps),
            haze_pixels: number("IGNITION_HAZE_PIXELS", quality.haze_pixels),
            // `IGNITION_FOG_SCALE` forces a divisor; 0 is the budget.
            fog_scale: std::env::var("IGNITION_FOG_SCALE")
                .ok()
                .and_then(|v| v.trim().parse::<u32>().ok())
                .unwrap_or(quality.fog_scale),
            taa: switch("IGNITION_TAA", quality.taa),
            ssr: switch("IGNITION_SSR", quality.ssr),
            ssao: switch("IGNITION_SSAO", quality.ssao),
            ..quality
        };
        // Which tier, and what it actually resolved to after any
        // per-dial override — because "I set IGNITION_QUALITY and
        // nothing changed" is otherwise a guess, and a stale
        // `IGNITION_FOG_STEPS` in a shell is exactly how that happens.
        // r[impl viz.quality-presets]
        tracing::info!(
            preset = preset.name(),
            fog_steps = live.fog_steps,
            haze_pixels = live.haze_pixels,
            fog_scale = live.fog_scale,
            taa = live.taa,
            ssr = live.ssr,
            ssao = live.ssao,
            "viz: render quality"
        );
        live
    }

    /// The same dials, with the raymarch made fine enough for the rig
    /// in front of it. A narrow shaft — a mini gobo mover's 11 degrees,
    /// a beam fixture's 2 — is a few decimetres across for most of its
    /// length, and at a live step count the fog samples cross it only
    /// once or twice per pixel: the shaft comes out as a string of dots
    /// and rings instead of a solid cone. Only a rig that actually cuts
    /// such a shaft pays for the finer march; a room of pars keeps the
    /// live count.
    #[must_use]
    pub fn for_rig(self, venue: &Venue, gdtf: Option<&GdtfLibrary>) -> Self {
        // An explicit `IGNITION_FOG_STEPS` is the operator comparing
        // counts on their own GPU; the rig does not get to overrule it.
        let forced = std::env::var("IGNITION_FOG_STEPS")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|n| *n > 0);
        // Only a tier that can afford it — see `fine_for_narrow_shafts`.
        let steps = match (forced, self.fine_for_narrow_shafts) {
            (Some(forced), _) => forced,
            (None, true) => {
                fog_steps_for(self.fog_steps, narrowest_shaft_full_angle_deg(venue, gdtf))
            }
            (None, false) => self.fog_steps,
        };
        Self {
            fog_steps: steps,
            ..self
        }
    }
}

/// The stage camera's EV100 with `VizConfig::exposure` at zero.
///
/// Lights now carry their real photometry (`spawn::spot_lumens` hands a
/// `SpotLight` the lumens an omnidirectional source of the fixture's
/// peak candela would have, nothing else), so the picture's level is
/// the camera's business, as it is in a venue: this is the exposure
/// that renders a 36 W par's 180 lux at 3 m as a soft wash on a black
/// deck and leaves a 150 W beam fixture saturating through its core.
/// Between Bevy's `EV100_INDOOR` (7) and a dim room; the old
/// `--exposure 12` multiplier on Bevy's Blender default (9.7) is
/// `9.7 - log2(12)`, which was 6.1. A stop more open since (#1149, the
/// owner's answer to the recital pilots: a song's colours, Gold above
/// all, read dark and olive through the haze; a stop up they read as
/// themselves, the beams' cores still short of clipping).
// r[impl viz.exposure] - one EV100 for the stage
pub const STAGE_EV100: f32 = 5.1;

/// The camera's exposure: `STAGE_EV100` less `ev_offset` stops, so a
/// positive offset opens the camera up.
// r[impl viz.exposure] - --exposure is stops on the stage EV
#[must_use]
pub fn stage_exposure(ev_offset: f32) -> bevy::camera::Exposure {
    bevy::camera::Exposure {
        ev100: STAGE_EV100 - ev_offset,
    }
}

/// How the exposure follows the frame: an eye, not a light meter.
///
/// Bevy's auto exposure aims the frame's average luminance at middle
/// grey, which for a black room with a band lit in the middle of it
/// means pinning the exposure at whatever its range allows: a dark
/// venue is *meant* to be dark. So the compensation curve does the
/// adapting instead: the exposure moves by `AUTO_EXPOSURE_GAIN` stops
/// per stop the frame's average sits from `CHORUS_LOG_LUMINANCE` — a
/// full chorus is the level the stage camera was set for and gets no
/// correction; a dark verse opens up part of the way toward it and a
/// blackout opens up `AUTO_EXPOSURE_RANGE_STOPS` and no further, so a
/// blackout stays black and a verse stays a verse.
///
/// The speeds are an eye's: a blackout into a full chorus is met in
/// about half a second; the chorus dropping to one par takes a couple
/// of seconds to open up to. A still has no time to adapt in, so
/// `instant` lands it on its level in one frame. The overlay is UI,
/// drawn after tonemapping, and is never metered.
// r[impl viz.post-processing] - the exposure adapts like an eye
pub fn auto_exposure(
    curves: &mut Assets<AutoExposureCompensationCurve>,
    instant: bool,
) -> AutoExposure {
    let range = AUTO_EXPOSURE_RANGE_STOPS;
    // Bevy steps the exposure by `speed * dt * delta / transition`
    // toward the target (`auto_exposure_step`), so `speed * dt` has to
    // stay below the transition distance or the step overshoots and
    // the exposure rings. Instant is a thousand stops a second against
    // a twenty-stop transition: an eighth of the gap per 10 ms frame, settled
    // within a still's settle frames, and stable up to an
    // 80 ms frame — a still's real frame time, never a video's, which
    // is why `run_export` adapts at the live speeds instead.
    let (speed_brighten, speed_darken, transition) = if instant {
        (
            AUTO_EXPOSURE_INSTANT_SPEED,
            AUTO_EXPOSURE_INSTANT_SPEED,
            AUTO_EXPOSURE_INSTANT_TRANSITION,
        )
    } else {
        (range / 2.0, range / 0.5, AUTO_EXPOSURE_LIVE_TRANSITION)
    };
    AutoExposure {
        // The histogram's span, in log2 luminance: everything a stage
        // can show, so no bin is ever dropped from the average.
        range: -10.0..=10.0,
        // Meter the middle of the histogram: the beam cores and the
        // black house are what an eye ignores.
        filter: 0.15..=0.85,
        speed_brighten,
        speed_darken,
        exponential_transition_distance: transition,
        compensation_curve: curves.add(adaptation_curve()),
        ..default()
    }
}

/// The compensation curve behind `auto_exposure`.
///
/// Bevy's target exposure is `compensation(average) - average`, so a line
/// of slope one through the chorus level is "no change", and this bends
/// it by `AUTO_EXPOSURE_GAIN` around that point, flat again once the
/// correction reaches `AUTO_EXPOSURE_RANGE_STOPS` either way.
///
/// # Panics
///
/// Never in practice: the five points built below are monotonic by
/// construction (see the comment on the function itself).
#[must_use]
// The five x-values above are a fixed, strictly increasing constant
// list, and `adaptation_stops` only ever bends the curve within
// `AUTO_EXPOSURE_RANGE_STOPS` of that line — the five points this builds
// are monotonic by construction, so `from_curve` cannot see a
// non-monotonic line here. There is no venue/show data anywhere in this
// path to hand a fallback a wrong answer instead.
#[expect(
    clippy::expect_used,
    reason = "the five points above are monotonic by construction; see the comment above"
)]
pub fn adaptation_curve() -> AutoExposureCompensationCurve {
    let reach = AUTO_EXPOSURE_RANGE_STOPS / AUTO_EXPOSURE_GAIN;
    let points: Vec<Vec2> = [
        -10.0,
        CHORUS_LOG_LUMINANCE - reach,
        CHORUS_LOG_LUMINANCE,
        CHORUS_LOG_LUMINANCE + reach,
        10.0,
    ]
    .into_iter()
    .map(|x| Vec2::new(x, x + adaptation_stops(x)))
    .collect();
    AutoExposureCompensationCurve::from_curve(bevy::curve::cubic_splines::LinearSpline::new(points))
        .expect("a monotonic line is a valid compensation curve")
}

/// How many stops the eye opens (positive) or closes for a frame whose
/// metered average is `log_luminance`, in log2 scene luminance at the
/// stage exposure.
// r[impl viz.post-processing] - the adaptation, as a number
#[must_use]
pub fn adaptation_stops(log_luminance: f32) -> f32 {
    (-AUTO_EXPOSURE_GAIN * (log_luminance - CHORUS_LOG_LUMINANCE))
        .clamp(-AUTO_EXPOSURE_RANGE_STOPS, AUTO_EXPOSURE_RANGE_STOPS)
}

/// How far, in stops, the auto exposure may pull the picture from
/// `stage_exposure` either way.
pub const AUTO_EXPOSURE_RANGE_STOPS: f32 = 1.5;

/// The instant adaptation's speed in stops per second and the distance
/// over which it goes exponential: a still's settle frames land it.
// 250 stops a second against the twenty-stop transition is an eighth of
// the gap per 10 ms frame and stays stable up to an 80 ms frame. It was
// 1000, stable only to 20 ms: a room with a model to draw (Room 138) runs
// slower than that while it loads, and the exposure rang out to full
// white or black.
const AUTO_EXPOSURE_INSTANT_SPEED: f32 = 2.5e2;
const AUTO_EXPOSURE_INSTANT_TRANSITION: f32 = 20.0;

/// How far from its target, in stops, a live adaptation eases in
/// exponentially rather than moving at full speed.
const AUTO_EXPOSURE_LIVE_TRANSITION: f32 = 0.5;

/// How long an export runs the clock before its first frame so the exposure
/// has adapted:
///
/// the full range at the slower (brightening) speed is a second and a third
/// to the transition distance, and the exponential tail inside it decays at
/// `speed / transition` = 1.5/s, another 2.6 seconds to a hundredth of a
/// stop; four seconds covers the worst case at any frame rate (the test
/// walks them).
pub const AUTO_EXPOSURE_PREROLL_SECS: f32 = 4.0;

/// One frame of Bevy's adaptation (`auto_exposure.wgsl`):
///
/// the exposure moves toward `target` by `delta * speed * dt / transition`,
/// capped at `speed * dt` — the same arithmetic, so the speeds can be
/// checked for ringing without a GPU.
#[must_use]
pub fn auto_exposure_step(
    exposure: f32,
    target: f32,
    speed_brighten: f32,
    speed_darken: f32,
    transition: f32,
    dt: f32,
) -> f32 {
    let delta = target - exposure;
    if target > exposure {
        let speed = speed_darken * dt;
        exposure + (delta * speed / transition).min(speed)
    } else {
        let speed = speed_brighten * dt;
        exposure + (delta * speed / transition).max(-speed)
    }
}

/// Stops of correction per stop the frame sits from the chorus level.
/// One would hold every look at the same brightness — a light meter,
/// not an eye; this leaves most of the show's dynamics in the picture.
pub const AUTO_EXPOSURE_GAIN: f32 = 0.5;

/// The metered log2 luminance of a full chorus at the stage exposure:
/// the level that gets no correction. Measured on *Bye Bye Bye*'s
/// chorus at Norco from the house.
pub const CHORUS_LOG_LUMINANCE: f32 = -3.4;

/// A look applied after tonemapping. `Neutral` is the tonemapper alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Grade {
    #[default]
    Neutral,
    /// Tungsten warmth, for a room lit by pars.
    Warm,
    /// A cool cast, for a rig that lives in blues.
    Cool,
    /// Saturation up: how a phone camera would show it.
    Punchy,
}

impl Grade {
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "neutral" => Self::Neutral,
            "warm" => Self::Warm,
            "cool" => Self::Cool,
            "punchy" => Self::Punchy,
            _ => return None,
        })
    }

    #[must_use]
    pub fn color_grading(self) -> bevy::render::view::ColorGrading {
        use bevy::render::view::ColorGrading;
        let mut grading = ColorGrading::default();
        match self {
            Self::Neutral => {}
            Self::Warm => grading.global.temperature = 0.15,
            Self::Cool => grading.global.temperature = -0.15,
            Self::Punchy => {
                grading.global.post_saturation = 1.25;
                grading.midtones.contrast = 1.1;
            }
        }
        grading
    }
}

/// The main camera's spec, kept so a programme or source camera can be
/// spawned later with the same post-processing.
#[derive(Resource, Clone, Copy)]
pub struct MainCameraSpec(pub(crate) CameraSpec);

/// Everything a main camera is spawned from.
#[derive(Clone, Copy)]
pub(crate) struct CameraSpec {
    pub view: ViewPreset,
    pub free: Option<(Vec3, Vec3)>,
    /// The free camera's view height, degrees, over the preset's.
    pub fov: Option<f32>,
    pub min: Vec3,
    pub max: Vec3,
    pub quality: RenderQuality,
    pub ev_offset: f32,
    pub auto_exposure: bool,
    pub grade: Grade,
}

impl CameraSpec {
    pub fn new(config: &VizConfig, quality: RenderQuality) -> Self {
        let (min, max) = config.venue.bounds();
        Self {
            view: config.view,
            free: config.camera,
            fov: config.camera_fov.filter(|_| config.camera.is_some()),
            min,
            max,
            quality,
            ev_offset: config.exposure,
            auto_exposure: config.auto_exposure,
            grade: config.grade,
        }
    }

    /// Where the camera looks: the stage centre for a preset, the
    /// operator's own target for a free camera. What depth of field
    /// focuses on.
    pub fn focus_distance(&self) -> f32 {
        let (eye, target) = self
            .free
            .unwrap_or_else(|| self.view.eye_target(self.min, self.max));
        eye.distance(target).max(0.5)
    }
}

/// Full beam angles below this need the finer march — see
/// `RenderQuality::for_rig`.
pub const NARROW_BEAM_FULL_ANGLE_DEG: f32 = 15.0;

/// The step count a narrow shaft needs to read as a solid cone in the
/// studio viewport: twice the live count, which is where the dots go.
pub const NARROW_BEAM_FOG_STEPS: u32 = 256;

/// `base`, raised to `NARROW_BEAM_FOG_STEPS` when the rig's narrowest
/// shaft-cutting beam is under `NARROW_BEAM_FULL_ANGLE_DEG`. Never
/// lowered: a still's count is already above it.
#[must_use]
pub fn fog_steps_for(base: u32, narrowest_shaft_full_angle_deg: Option<f32>) -> u32 {
    match narrowest_shaft_full_angle_deg {
        Some(angle) if angle < NARROW_BEAM_FULL_ANGLE_DEG => base.max(NARROW_BEAM_FOG_STEPS),
        _ => base,
    }
}

/// The full beam angle of the narrowest patched fixture bright enough
/// per-direction to cut a shaft (see `SHAFT_CANDELA_THRESHOLD`), if any.
///
/// The angle is the profile's where one resolves, the patch's only
/// otherwise — the same rule the emitters follow.
pub fn narrowest_shaft_full_angle_deg(venue: &Venue, gdtf: Option<&GdtfLibrary>) -> Option<f32> {
    use crate::fixture_profile::{SHAFT_CANDELA_THRESHOLD, peak_candela};
    use crate::spawn::fixture_optics;
    venue
        .fixtures
        .iter()
        .filter(|f| f.patched)
        .filter_map(|f| {
            let manufacturer = f.manufacturer.as_deref().unwrap_or("");
            let model = f.model.as_deref().unwrap_or("");
            let profile = gdtf.and_then(|lib| lib.find(manufacturer, model));
            let half = fixture_optics(f, profile).beam_half_deg;
            let lumens = crate::fixture_profile::rig_lumens(manufacturer, model);
            (peak_candela(lumens, half) >= SHAFT_CANDELA_THRESHOLD).then_some(half * 2.0)
        })
        .min_by(f32::total_cmp)
}

/// The visualizer itself: resources, the venue spawn, and the per-frame live
/// update.
///
/// Deliberately free of any window or camera setup, so the windowed and
/// headless paths can each supply their own render target and otherwise
/// share everything.
pub struct VizPlugin {
    pub config: VizConfig,
    pub dmx: DmxUniverses,
    /// Taken on `build`, since `Plugin::build` only gets `&self` and a
    /// parsed GDTF library is neither cloneable nor cheap. A `Mutex`
    /// rather than a `Cell` because a `Plugin` must be `Sync`.
    pub gdtf: Mutex<Option<GdtfLibrary>>,
}

impl Plugin for VizPlugin {
    fn build(&self, app: &mut App) {
        // The spot shadow map's size (`IGNITION_SHADOW_MAP`); Bevy's
        // default is 1024.
        if let Some(size) = std::env::var("IGNITION_SHADOW_MAP")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|n| *n >= 256)
        {
            app.insert_resource(bevy::light::PointLightShadowMap { size });
        }
        // The main camera's spec, so a programme or source camera can be
        // spawned later with the same post-processing. Computed in its
        // own statement: the builder chain below takes the GDTF library
        // out of the same mutex, and a guard alive across the chain
        // deadlocks.
        let spec = {
            let gdtf = self
                .gdtf
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            CameraSpec::new(
                &self.config,
                self.config
                    .quality
                    .for_rig(&self.config.venue, gdtf.as_ref()),
            )
        };
        app.insert_resource(ClearColor(Color::BLACK))
            .insert_resource(VenueRes(self.config.venue.clone()))
            .insert_resource(DmxRes(self.dmx.clone()))
            .insert_resource(VizSettings {
                haze: self.config.haze,
                ambient: self.config.ambient,
                show_props: self.config.show_props,
                overlay: false,
                fps: false,
                exclude: self.config.exclude.clone(),
                body_glow: self.config.body_glow,
                reflective_deck: self.config.quality.ssr,
                screen_content: self.config.screen_content.clone(),
                canvas_content: self.config.canvas_content.clone(),
                canvas_focus: self.config.canvas_focus.clone(),
                assets_dir: self.config.assets_dir.clone(),
            })
            .insert_resource(GdtfLibraryRes(
                self.gdtf
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take(),
            ))
            .add_plugins(crate::haze::HazePlugin)
            .add_plugins(AirBeamsIfChosen)
            // GLB fixture parts: the placeholder-to-scene swap.
            .add_plugins(crate::gdtf_assets::GdtfAssetsPlugin)
            .add_plugins(crate::gobo::GoboPlugin)
            .add_plugins(crate::haze_texture::HazeTexturePlugin)
            // Not in `DefaultPlugins`: the eye that follows the frame.
            .add_plugins(bevy::post_process::auto_exposure::AutoExposurePlugin)
            .init_resource::<LiveDmx>()
            // Room for the whole rig's lights before the GPU clustering
            // buffers have to grow (see `widen_light_clusters`).
            .add_systems(Startup, widen_light_clusters)
            // The cameras: presets, the ten slots, the programme view.
            .insert_resource(crate::camera::active_from_config(&self.config))
            .insert_resource(MainCameraSpec(spec))
            .insert_resource(crate::camera::ProgrammeView {
                target: Handle::default(),
                size: crate::camera::SOURCE_SIZE,
                host_wants: false,
                canvas_wants: false,
                camera: None,
            })
            .init_resource::<crate::camera::CameraSources>()
            .init_resource::<crate::camera::CanvasSwitches>()
            .add_systems(Startup, allocate_programme_target.before(spawn_venue))
            .init_resource::<crate::controls::CameraInputs>()
            .init_resource::<crate::controls::WindowPointer>()
            .insert_resource(crate::controls::VenueDir(self.config.venue_dir.clone()))
            .add_systems(
                Update,
                (
                    crate::controls::window_camera_input,
                    crate::controls::apply_camera_input,
                    crate::camera::camera_keys,
                    crate::camera::apply_canvas_switches,
                    crate::camera::manage_camera_views,
                    crate::camera::drive_camera,
                )
                    .chain(),
            )
            .add_systems(Startup, spawn_venue)
            .add_systems(Startup, crate::environment::spawn_environment)
            .add_systems(
                Update,
                (
                    crate::environment::apply_environment,
                    crate::environment::see_through_drapes,
                )
                    .chain(),
            )
            // The frame in, then decoded, then drawn: a beam reflects this
            // frame's bytes, not last frame's.
            .add_systems(
                Update,
                (
                    apply_ambient,
                    resolve_live_dmx,
                    update_live_fixtures,
                    update_fixture_bodies,
                )
                    .chain(),
            )
            .add_systems(Update, crate::props::pose_new_characters)
            // After transform propagation, because a beam's world pose is
            // whatever the joints `update_live_fixtures` just moved ended
            // up producing — see `update_beams`.
            .add_systems(
                PostUpdate,
                update_beams.after(bevy::transform::TransformSystems::Propagate),
            );
        #[cfg(not(target_arch = "wasm32"))]
        app.add_systems(Update, crate::venue_watch::venue_watch);
    }
}

/// Opens a window on the venue, lit by what arrives on the wire, until it
/// is closed; or, for a still, waits for the first frame to arrive and
/// renders it. The wire is the only input, what the viewer shows is what
/// was sent; or a frame given (`Input::frame`), which is all it shows.
#[cfg(not(target_arch = "wasm32"))]
pub fn run(config: VizConfig, input: &Input, gdtf: Option<GdtfLibrary>) {
    let dmx = DmxUniverses::new();
    match &input.frame {
        Some(frame) => {
            for (universe, levels) in frame {
                dmx.write_universe(*universe, levels);
            }
        }
        None => start_input(&config.venue, input, &dmx),
    }
    match config.snapshot.clone() {
        Some(path) => {
            let arrived = input.frame.is_some() || wait_for_dmx(&dmx, config.wait);
            tracing::info!(arrived, wait_secs = config.wait.as_secs_f64(), "visualizer-3d: still");
            run_snapshot(config, dmx, gdtf, &path);
        }
        None => run_windowed(config, dmx, gdtf),
    }
}

/// Whether a frame arrives within `wait`. (An app may read the clock.)
#[cfg(not(target_arch = "wasm32"))]
fn wait_for_dmx(dmx: &DmxUniverses, wait: std::time::Duration) -> bool {
    let began = std::time::Instant::now();
    while began.elapsed() < wait {
        if !dmx.snapshot().is_empty() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    !dmx.snapshot().is_empty()
}

/// Starts the listeners' threads: sACN and Art-Net, into `dmx`. A browser
/// has no sockets: there the page hands the frames in.
#[cfg(not(target_arch = "wasm32"))]
pub fn start_input(venue: &Venue, input: &Input, dmx: &DmxUniverses) {
    dmx::spawn_sacn_listener(dmx.clone(), input.max_universe, input.sacn_port);
    dmx::spawn_artnet_listener(dmx.clone(), dmx::artnet_universes(venue), input.artnet_port);
}

/// `IGNITION_FULLSCREEN=1`: borderless fullscreen on display
/// `IGNITION_MONITOR` (an index, 0 the first; else the current one). Else a
/// window.
#[cfg(not(target_arch = "wasm32"))]
fn window_mode() -> bevy::window::WindowMode {
    use bevy::window::{MonitorSelection, WindowMode};
    if !std::env::var("IGNITION_FULLSCREEN").is_ok_and(|v| v == "1") {
        return WindowMode::Windowed;
    }
    let monitor = std::env::var("IGNITION_MONITOR")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map_or(MonitorSelection::Current, MonitorSelection::Index);
    WindowMode::BorderlessFullscreen(monitor)
}

#[cfg(not(target_arch = "wasm32"))]
fn run_windowed(
    config: VizConfig,
    dmx: DmxUniverses,
    gdtf: Option<GdtfLibrary>,
) {
    let quality = config.quality.for_rig(&config.venue, gdtf.as_ref());
    let spec = CameraSpec::new(&config, quality);
    let (width, height) = (config.width, config.height);
    let assets_dir = config.assets_dir.clone();

    let mut app = App::new();
    // Redraw every frame, focused or not: what moves the picture is DMX
    // arriving on the network, which isn't a window event, so a reactive
    // loop would freeze until the mouse moved.
    app.insert_resource(bevy::winit::WinitSettings {
        focused_mode: bevy::winit::UpdateMode::Continuous,
        unfocused_mode: bevy::winit::UpdateMode::Continuous,
    });
    app
        // Before `DefaultPlugins`: an asset source must exist before the
        // asset server is built. See `gdtf_assets`.
        .add_plugins(crate::gdtf_assets::GdtfSourcePlugin)
        .add_plugins(crate::environment::EnvironmentSourcePlugin::for_venue(
            &config.venue,
        ))
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: assets_dir,
                    // No `.meta` files ship beside the assets: never ask
                    // for them.
                    meta_check: bevy::asset::AssetMetaCheck::Never,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "3D Visualizer".into(),
                        // The Wayland app id / X11 WM_CLASS: what a window
                        // rule matches (fullscreen on the stage monitor).
                        name: Some("dev.fts.visualizer-3d".into()),
                        resolution: (width, height).into(),
                        mode: window_mode(),
                        ..default()
                    }),
                    ..default()
                })
                // The telemetry subscriber is already installed (`main`).
                .disable::<bevy::log::LogPlugin>(),
        )
        .add_plugins(VizPlugin {
            config,
            dmx,
            gdtf: Mutex::new(gdtf),
        })
        .add_systems(
            Startup,
            move |mut commands: Commands,
                  mut curves: ResMut<Assets<AutoExposureCompensationCurve>>| {
                spawn_camera(&mut commands, &mut curves, spec);
            },
        );
    app.run();
}

/// Threads a headless app's task pools may use, from `IGNITION_THREADS`:
/// several renders side by side each spawn a worker per core otherwise,
/// and the workers spend the machine spinning against each other.
fn headless_threads() -> Option<usize> {
    std::env::var("IGNITION_THREADS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
}

/// A headless app rendering into an offscreen image target, finished
/// and cleaned up, its sub-apps handed back for a loop to pump by hand.
pub struct Headless {
    pub subapps: SubApps,
    target: RenderTarget,
}

impl Headless {
    /// The app, built and finished, with no window: what a still renders
    /// with, and what the tests start.
    #[must_use]
    pub fn build(
        config: VizConfig,
        dmx: DmxUniverses,
            gdtf: Option<GdtfLibrary>,
    ) -> Self {
        Self::assemble(config, dmx, gdtf, Target::Image)
    }

    /// The app drawing into texture views its caller gives
    /// ([`Headless::set_view`]) on the app's own device
    /// ([`Headless::render_device`]), each frame finished on the GPU when
    /// [`Headless::step`] returns: rendering isn't pipelined, so the frame a
    /// step draws is that step's. Nothing is drawn before a view is set.
    #[must_use]
    pub fn build_for_views(config: VizConfig, dmx: DmxUniverses, gdtf: Option<GdtfLibrary>) -> Self {
        Self::assemble(config, dmx, gdtf, Target::Views)
    }

    fn assemble(config: VizConfig, dmx: DmxUniverses, gdtf: Option<GdtfLibrary>, target: Target) -> Self {
        let quality = config.quality.for_rig(&config.venue, gdtf.as_ref());
        let spec = CameraSpec::new(&config, quality);
        let (width, height) = (config.width, config.height);

        let assets_dir = config.assets_dir.clone();
        let mut app = App::new();
        app.add_plugins(crate::gdtf_assets::GdtfSourcePlugin);
        app.add_plugins(crate::environment::EnvironmentSourcePlugin::for_venue(
            &config.venue,
        ));
        app.add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: assets_dir,
                    meta_check: bevy::asset::AssetMetaCheck::Never,
                    ..default()
                })
                .set(WindowPlugin {
                    // A lot of Bevy still expects the plugin to be present,
                    // just with nothing to show.
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .set(RenderPlugin {
                    // Otherwise the first frames render with pipelines that
                    // have not finished compiling, and a snapshot can catch
                    // a scene mid-warm-up.
                    synchronous_pipeline_compilation: true,
                    ..default()
                })
                .set(TaskPoolPlugin {
                    task_pool_options: headless_threads()
                        .map_or_else(TaskPoolOptions::default, TaskPoolOptions::with_num_threads),
                })
                // The telemetry subscriber is already installed (`main`).
                .disable::<bevy::log::LogPlugin>()
                .disable::<WinitPlugin>(),
        )
        .add_plugins(VizPlugin {
            config,
            dmx,
            gdtf: Mutex::new(gdtf),
        });

        let target: RenderTarget = match target {
            Target::Views => {
                // A frame drawn the step it is asked for, not the next.
                app.add_plugins(PipelinedOff);
                RenderTarget::TextureView(VIEW)
            }
            Target::Image => image_target(&mut app, width, height),
        };

        let camera_target = target.clone();
        app.add_systems(
            Startup,
            move |mut commands: Commands,
                  mut curves: ResMut<Assets<AutoExposureCompensationCurve>>| {
                // `RenderTarget` is its own component — adding it to the
                // camera is what points it at the offscreen image instead
                // of a window.
                let camera = spawn_camera(&mut commands, &mut curves, spec);
                commands.entity(camera).insert(camera_target.clone());
            },
        );

        // No `run()`: the schedule runner is replaced by the caller's
        // loop, so the app has to be finished and cleaned up by hand.
        app.finish();
        app.cleanup();
        let subapps: SubApps = std::mem::take(app.sub_apps_mut());
        Self { subapps, target }
    }

    /// One frame, waited for on the GPU so a capture requested this
    /// frame is complete before the next one starts.
    // A `PollError` here means the GPU device itself is gone (lost or
    // timed out): every frame after this one would fail the same poll.
    #[expect(
        clippy::expect_used,
        reason = "a lost GPU device has no fallback; see the comment above"
    )]
    pub fn step(&mut self) {
        self.subapps.update();
        self.subapps
            .main
            .world()
            .resource::<RenderDevice>()
            .wgpu_device()
            .poll(PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .expect("polling the render device");
    }

    /// The device the app draws with: where the views for
    /// [`Headless::build_for_views`] are made.
    #[must_use]
    pub fn render_device(&self) -> wgpu::Device {
        self.subapps.main.world().resource::<RenderDevice>().wgpu_device().clone()
    }

    /// Draw the next frames into `view` (made on
    /// [`Headless::render_device`]), for an app built with
    /// [`Headless::build_for_views`].
    pub fn set_view(&mut self, view: bevy::render::texture::ManualTextureView) {
        self.world_mut().resource_mut::<bevy::render::texture::ManualTextureViews>().insert(VIEW, view);
    }

    /// The main world, to read what was spawned and what it shows.
    pub fn world_mut(&mut self) -> &mut World {
        self.subapps.main.world_mut()
    }

    // `self.target` is always built in `build` as an `Image` handle.
    #[expect(
        clippy::expect_used,
        reason = "self.target is always an Image handle; see the comment above"
    )]
    pub(crate) fn target_image(&self) -> Handle<Image> {
        self.target
            .as_image()
            .expect("offscreen target is an image")
            .clone()
    }
}

/// What a headless app draws into.
enum Target {
    /// An image of its own, read back by whoever wants its pixels.
    Image,
    /// The view its caller sets, under [`VIEW`].
    Views,
}

/// The one view a [`Target::Views`] app draws into.
const VIEW: bevy::camera::ManualTextureViewHandle = bevy::camera::ManualTextureViewHandle(0);

/// Rendering in step with the main world: the render sub-app stays in the
/// app (no render thread), so the frame a step extracts is drawn by it.
struct PipelinedOff;

impl Plugin for PipelinedOff {
    fn build(&self, app: &mut App) {
        // The pipelining plugin takes the render app away in `cleanup` when
        // this sub-app exists; without it the render app stays. The browser
        // has no render thread (no `pipelined_rendering` there): nothing to take.
        #[cfg(not(target_arch = "wasm32"))]
        app.remove_sub_app(bevy::render::pipelined_rendering::RenderExtractApp);
        #[cfg(target_arch = "wasm32")]
        let _ = app;
    }
}

/// The offscreen image a headless app draws into, read back by whoever
/// wants its pixels.
fn image_target(app: &mut App, width: u32, height: u32) -> RenderTarget {
    let mut target = Image::new_uninit(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    // COPY_SRC: Studio's pane reads every frame back (`process_view`).
    target.texture_descriptor.usage |= TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;
    app.world_mut().resource_mut::<Assets<Image>>().add(target).into()
}

/// No window, no winit — an offscreen image target, the loop pumped by
/// hand, and the GPU polled between frames.
#[cfg(not(target_arch = "wasm32"))]
fn run_snapshot(
    config: VizConfig,
    dmx: DmxUniverses,
    gdtf: Option<GdtfLibrary>,
    path: &Path,
) {
    let settle_frames = config.settle_frames.max(1);
    let mut headless = Headless::build(config, dmx, gdtf);
    for _ in 0..settle_frames {
        headless.step();
    }
    let out = path.to_path_buf();
    let image = headless.target_image();
    headless
        .subapps
        .main
        .world_mut()
        .spawn(Screenshot::image(image))
        .observe(save_to_disk(out));
    // The capture is queued on the render world and the PNG encode runs
    // on a task pool thread, so the app has to keep stepping for a few
    // frames afterwards, and then outlive the encode itself — dropping
    // `subapps` takes the task pools down with it.
    for _ in 0..8 {
        headless.step();
    }
    let now = std::time::Instant::now();
    let deadline = now
        .checked_add(std::time::Duration::from_secs(10))
        .unwrap_or(now);
    while !path.exists() && std::time::Instant::now() < deadline {
        headless.step();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if !path.exists() {
        tracing::error!(path = %path.display(), "visualizer-3d: the snapshot never reached its file");
    }
}

/// The camera every mode uses: HDR so bloom has something above white to
/// work with, a tonemapper that desaturates as it clips, and the preset's
/// own framing.
/// The programme camera's texture, allocated before the venue spawns so
/// a `camera:programme` canvas can bind it at spawn.
fn allocate_programme_target(
    mut images: ResMut<Assets<Image>>,
    mut programme: ResMut<crate::camera::ProgrammeView>,
) {
    programme.target = images.add(crate::camera::camera_target(programme.size));
}

/// Grows the clustering buffers past what this rig will ever need.
///
/// A Startup system rather than an inserted resource because the plugin
/// builds `GlobalClusterSettings` from the device's own capabilities —
/// whether storage buffers and GPU clustering are supported at all — and
/// replacing it wholesale would mean deciding those here, wrongly, on
/// hardware this code cannot see.
fn widen_light_clusters(mut settings: ResMut<bevy::light::cluster::GlobalClusterSettings>) {
    if let Some(gpu) = settings.gpu_clustering.as_mut() {
        gpu.initial_z_slice_list_capacity = gpu.initial_z_slice_list_capacity.max(4096);
        gpu.initial_index_list_capacity = gpu.initial_index_list_capacity.max(16384);
    }
}

/// Spawns a main camera from `spec`, with every post-process the
/// quality asks for. The optional extras go on afterwards, so the
/// bundle itself stays one static tuple.
// r[impl viz.post-processing] - each feature is a RenderQuality switch
/// The analytic beam pass, unless the fog was asked for instead
/// (`IGNITION_BEAMS=0`, `beams.rs`).
struct AirBeamsIfChosen;

impl Plugin for AirBeamsIfChosen {
    fn build(&self, app: &mut App) {
        if crate::beams::air_path() == crate::beams::AirPath::Beams {
            app.add_plugins(crate::beams::AirBeamsPlugin);
        }
    }
}

/// Whether the froxel volumetric path was asked for (`IGNITION_FROXEL=1`).
///
/// It was Ignition's own compute pass inside the vendored `bevy_pbr`
/// 0.19.1, opt-in and never the default. It was not carried to the Bevy
/// pin (vendor/bevy_pbr/FTS-PATCH.md): the analytic beam renderer
/// replaces the fog altogether. Asking for it is answered with a warning
/// and the march.
#[must_use]
pub fn froxels_wanted() -> bool {
    std::env::var("IGNITION_FROXEL").is_ok_and(|v| v.trim() == "1")
}

pub(crate) fn spawn_camera(
    commands: &mut Commands,
    curves: &mut Assets<AutoExposureCompensationCurve>,
    spec: CameraSpec,
) -> Entity {
    use bevy::anti_alias::taa::TemporalAntiAliasing;
    use bevy::core_pipeline::prepass::{DeferredPrepass, DepthPrepass, NormalPrepass};
    use bevy::pbr::{ScreenSpaceAmbientOcclusion, ScreenSpaceReflections};
    use bevy::post_process::dof::{DepthOfField, DepthOfFieldMode};

    let CameraSpec {
        view,
        free,
        fov,
        min,
        max,
        quality,
        ev_offset,
        auto_exposure: adapt,
        grade,
    } = spec;
    let mut camera = commands.spawn((
        Camera3d::default(),
        crate::camera::MainCamera,
        if quality.msaa {
            Msaa::default()
        } else {
            Msaa::Off
        },
        // Where shadow level-of-detail is measured from. Bevy warns when
        // point or spot lights exist and nothing declares one — which is
        // every frame here, since a lighting rig is nothing but point and
        // spot lights. Putting it on the camera is the intended answer:
        // detail should fall off with distance from the viewer.
        bevy::camera::ShadowLodOrigin,
        // Without HDR the additive beam material clips at 1.0 and there
        // is nothing left above white for bloom to find — which is most
        // of what makes a beam read as light rather than as a shape.
        Hdr,
        // The lights are real photometry; this is the camera set for
        // the stage, and the operator's `--exposure` is stops on it.
        stage_exposure(ev_offset),
        Projection::Perspective(PerspectiveProjection {
            fov: fov.unwrap_or_else(|| view.fov_y_deg()).to_radians(),
            near: 0.05,
            far: view.far(min, max),
            ..default()
        }),
        // Desaturates toward white as it clips, which is what stops a
        // saturated red wash from flattening into one flat red — the
        // exact failure the hand-written ACES pass produced.
        Tonemapping::TonyMcMapface,
        grade.color_grading(),
        Bloom::NATURAL,
        match free {
            Some((eye, target)) => ViewPreset::free_transform(eye, target),
            None => view.transform(min, max),
        },
        // The haze: marched on this camera at full size for a still, or
        // on a camera of its own at a fraction of the size for a live
        // view — `haze.rs` reads this and sets up whichever. The step
        // count is per pixel; a still goes well above the default 64
        // because a beam crossing a 20 m room at the default spacing
        // comes out in stair-steps, and a live view pays for fewer
        // pixels instead.
    ));
    // What draws the light in the air: the beam pass, or (only to compare
    // the two) the fog marched on this camera or on a haze camera of its
    // own, which `haze.rs` sets up from `HazeView`.
    // r[impl viz.haze-is-volumetric] - one of the two draws the air, never both
    match crate::beams::air_path() {
        crate::beams::AirPath::Beams => {
            camera.insert(crate::beams::beam_camera(quality.fog_steps));
        }
        crate::beams::AirPath::Fog => {
            camera.insert(crate::haze::HazeView {
                fog_steps: quality.fog_steps,
                scale: quality.fog_scale,
                pixels: quality.haze_pixels,
            });
        }
    }
    // r[impl viz.haze-is-volumetric] - the screen-space march is the one path
    if froxels_wanted() {
        tracing::warn!(
            "IGNITION_FROXEL=1 is ignored: the froxel volumetrics were not carried to this \
             Bevy (vendor/bevy_pbr/FTS-PATCH.md); the screen-space march draws the haze"
        );
    }
    if adapt {
        camera.insert(auto_exposure(curves, quality.instant_adaptation));
    }
    if quality.taa && !quality.msaa {
        camera.insert(TemporalAntiAliasing::default());
    }
    // The deck is the one deferred material (`spawn::deck`), so the
    // prepasses are not optional wherever it has to appear — the
    // reflections that march against them are.
    //
    // These used to be one switch, and that is a bug waiting to be
    // found: turning `ssr` off to make a preview camera cheaper took
    // `DeferredPrepass` with it, and the pane rendered nothing at all.
    // A camera can want the deferred path and not want reflections;
    // saying so takes two flags.
    // r[impl viz.post-processing] - the deferred path and the reflections are separate costs
    if quality.ssr || quality.deferred {
        camera.insert((DepthPrepass, DeferredPrepass));
    }
    if quality.ssr {
        camera.insert(ScreenSpaceReflections {
            // A wet deck, not a mirror: the reflection fades out
            // toward the deck's own roughness.
            max_perceptual_roughness: 0.3..0.45,
            ..default()
        });
    }
    if quality.ssao {
        camera.insert((
            DepthPrepass,
            NormalPrepass,
            ScreenSpaceAmbientOcclusion {
                quality_level: bevy::pbr::ScreenSpaceAmbientOcclusionQualityLevel::Medium,
                ..default()
            },
        ));
    }
    if quality.dof {
        camera.insert(DepthOfField {
            mode: DepthOfFieldMode::Bokeh,
            focal_distance: spec.focus_distance(),
            // Open enough to soften the far wall behind the band, not
            // so open the drummer goes with it.
            aperture_f_stops: 2.0,
            ..default()
        });
    }
    camera.id()
}


