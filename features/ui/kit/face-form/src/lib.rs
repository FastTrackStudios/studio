//! The form factors a face comes in, their sizes and what each must show:
//! plain data, so a view model can say which a lane draws without drawing
//! (the `face` kit draws them).

/// A size in the faces' logical points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    pub const fn new(width: f64, height: f64) -> Size {
        Size { width, height }
    }
}

/// How big a face in a form factor is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SizeRule {
    /// Always this size; `bleed` is the margin round it the face may draw
    /// into (an outline, a glow), up to its neighbours.
    Fixed { size: Size, bleed: f64 },
    /// A rack: the face's own width, and its height for two units scaled
    /// by the units (a 1U face is half a 2U one: the faces are drawn at 2U).
    Rack { units: u8 },
    /// The size the face asks for, resizable from there.
    Responsive,
}

/// What a face in a form factor must show and let a person do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exposes {
    /// The processor's on/off (a pedal's footswitch, a block's lamp).
    pub bypass: bool,
    /// The name (and its preset's) on the face.
    pub name: bool,
    /// The most controls it has room for; `None`: every one.
    pub controls: Option<usize>,
    /// Drawn hardware (a panel, a picture of what it does), or the controls
    /// alone.
    pub artwork: bool,
}

/// The shapes a face comes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FormFactor {
    /// A block of Signal's routing grid: a square picture of what it does
    /// (`plugin-faces`' `rig_cells`: 184 pt, twice the grid's 92 pt cell,
    /// in a 16 pt bleed).
    Block,
    /// A strip in a track's FX lane, one of two stacked (`plugin-faces`'
    /// `lane::Shape::Lane`: 760 × 164).
    Lane,
    /// Alone in the lane (`Shape::Tall`: 760 × 328).
    LaneTall,
    /// A stomp box, portrait (`rig_blues`' pedals: 390 × 844).
    Pedal,
    /// An amp head (`rig_faces::AMP`: 792 × 392).
    AmpHead,
    /// A 19" rack unit, 1 to 3 units tall (`fts-audio-ui`'s `EditorForm::Rack*U`;
    /// the faces are drawn at 2U, 960 × 300 for the reverb).
    Rack { units: u8 },
    /// 500-series modules side by side, 1 or 2 (`EditorForm::Series500*`:
    /// 38 × 133 mm at 7.4 pt/mm each).
    Series500 { slots: u8 },
    /// The plug-in's own panel: everything, at the size it asks for
    /// (`EditorForm::Responsive`).
    Panel,
    /// The smallest useful view: the controls, nothing else
    /// (`EditorForm::Mini`).
    Mini,
}

/// A 500-series slot, in points (`fts-audio-ui`'s `form.rs`).
const SERIES_500_SLOT: Size = Size::new(38.0 * 7.4, 133.0 * 7.4);

impl FormFactor {
    /// Every form factor, smallest picture first.
    pub const ALL: [FormFactor; 11] = [
        FormFactor::Block,
        FormFactor::Mini,
        FormFactor::Lane,
        FormFactor::LaneTall,
        FormFactor::Pedal,
        FormFactor::AmpHead,
        FormFactor::Rack { units: 1 },
        FormFactor::Rack { units: 2 },
        FormFactor::Rack { units: 3 },
        FormFactor::Series500 { slots: 1 },
        FormFactor::Series500 { slots: 2 },
    ];

    /// Stable id (what a session or a chain view keeps): `block`, `rack_2u`, `series_500_x2`…
    pub fn id(self) -> &'static str {
        match self {
            FormFactor::Block => "block",
            FormFactor::Lane => "lane",
            FormFactor::LaneTall => "lane_tall",
            FormFactor::Pedal => "pedal",
            FormFactor::AmpHead => "amp_head",
            FormFactor::Rack { units: 1 } => "rack_1u",
            FormFactor::Rack { units: 3 } => "rack_3u",
            FormFactor::Rack { .. } => "rack_2u",
            FormFactor::Series500 { slots: 2 } => "series_500_x2",
            FormFactor::Series500 { .. } => "series_500",
            FormFactor::Panel => "panel",
            FormFactor::Mini => "mini",
        }
    }

    /// The form factor `id` names.
    pub fn from_id(id: &str) -> Option<FormFactor> {
        FormFactor::ALL.into_iter().chain([FormFactor::Panel]).find(|form| form.id() == id)
    }

    /// How big a face in it is.
    pub fn size(self) -> SizeRule {
        let fixed = |width, height| SizeRule::Fixed {
            size: Size::new(width, height),
            bleed: 0.0,
        };
        match self {
            FormFactor::Block => SizeRule::Fixed {
                size: Size::new(184.0, 184.0),
                bleed: 16.0,
            },
            FormFactor::Lane => fixed(760.0, 164.0),
            FormFactor::LaneTall => fixed(760.0, 328.0),
            FormFactor::Pedal => fixed(390.0, 844.0),
            FormFactor::AmpHead => fixed(792.0, 392.0),
            FormFactor::Rack { units } => SizeRule::Rack { units: units.clamp(1, 3) },
            FormFactor::Series500 { slots } => {
                let slots = f64::from(slots.clamp(1, 2));
                fixed(SERIES_500_SLOT.width * slots, SERIES_500_SLOT.height)
            }
            FormFactor::Panel | FormFactor::Mini => SizeRule::Responsive,
        }
    }

    /// The size of a face in it, for a face that asks for `preferred`
    /// (its own drawing at 2U, or its panel).
    pub fn size_for(self, preferred: Size) -> Size {
        match self.size() {
            SizeRule::Fixed { size, .. } => size,
            SizeRule::Rack { units } => Size::new(preferred.width, preferred.height * f64::from(units) / 2.0),
            SizeRule::Responsive => preferred,
        }
    }

    /// What a face in it must show.
    pub fn exposes(self) -> Exposes {
        let with = |controls: Option<usize>, artwork| Exposes {
            bypass: true,
            name: true,
            controls,
            artwork,
        };
        match self {
            // The grid's block: its name and preset on bands, its picture,
            // its lamp; the unit's one or two defining knobs (`rig_units`).
            FormFactor::Block => with(Some(2), true),
            FormFactor::Lane => with(Some(8), true),
            FormFactor::LaneTall => with(Some(16), true),
            // A footswitch and up to six knobs.
            FormFactor::Pedal => with(Some(6), true),
            FormFactor::AmpHead => with(Some(12), true),
            FormFactor::Rack { units } => with(Some(8 * usize::from(units.clamp(1, 3))), true),
            FormFactor::Series500 { slots } => with(Some(6 * usize::from(slots.clamp(1, 2))), true),
            FormFactor::Panel => with(None, true),
            FormFactor::Mini => Exposes {
                bypass: false,
                name: false,
                controls: None,
                artwork: false,
            },
        }
    }
}
