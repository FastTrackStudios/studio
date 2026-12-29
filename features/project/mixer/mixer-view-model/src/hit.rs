//! Where a strip is hit, and what a press there asks for.
//!
//! A theme's `mcp.strip` page places its hit areas (`@fader`, `@mute`, …);
//! the host reports which one a press landed on, by name, and this table
//! says what that press does. One table for every host (the mixer's canvas,
//! a lone strip, a script pointing at `data-control`), so two hosts can't
//! give the same area two meanings.

use crate::{Edit, Strip, gesture};

/// Every hit area a strip's page may place, by what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Control {
    Fader,
    Pan,
    Width,
    Trim,
    Mute,
    Solo,
    SoloSafe,
    Arm,
    Monitor,
    Phase,
    Fx,
    Sends,
    /// The level of the send its strip shows ([`crate::StripSend`]).
    SendLevel,
    Routing,
    Input,
    Output,
    PanMode,
    Automation,
    Group,
    Name,
    Notes,
    Icon,
    Readout,
    Folder,
    Clip,
}

impl Control {
    /// Every control, in the strip's order from the top.
    pub const ALL: &[Control] = &[
        Control::Input,
        Control::Trim,
        Control::Phase,
        Control::Fx,
        Control::Sends,
        Control::SendLevel,
        Control::Routing,
        Control::Output,
        Control::PanMode,
        Control::Pan,
        Control::Width,
        Control::Clip,
        Control::Fader,
        Control::Readout,
        Control::Mute,
        Control::Solo,
        Control::SoloSafe,
        Control::Arm,
        Control::Monitor,
        Control::Automation,
        Control::Group,
        Control::Icon,
        Control::Name,
        Control::Notes,
        Control::Folder,
    ];

    /// What a page calls it (`@solo-safe`) and a script points at
    /// (`data-control="solo-safe"`): the same word.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Control::Fader => "fader",
            Control::Pan => "pan",
            Control::Width => "width",
            Control::Trim => "trim",
            Control::Mute => "mute",
            Control::Solo => "solo",
            Control::SoloSafe => "solo-safe",
            Control::Arm => "arm",
            Control::Monitor => "monitor",
            Control::Phase => "phase",
            Control::Fx => "fx",
            Control::Sends => "sends",
            Control::SendLevel => "send-level",
            Control::Routing => "routing",
            Control::Input => "input",
            Control::Output => "output",
            Control::PanMode => "pan-mode",
            Control::Automation => "automation",
            Control::Group => "group",
            Control::Name => "name",
            Control::Notes => "notes",
            Control::Icon => "icon",
            Control::Readout => "readout",
            Control::Folder => "folder",
            Control::Clip => "clip",
        }
    }

    /// The control a page's hit area `name` is; `None` for one no strip has.
    #[must_use]
    pub fn named(name: &str) -> Option<Control> {
        Control::ALL.iter().copied().find(|control| control.name() == name)
    }

    /// The pointer over it.
    #[must_use]
    pub const fn cursor(self) -> Cursor {
        match self {
            Control::Fader | Control::Pan | Control::Width | Control::Trim | Control::SendLevel => Cursor::Drag,
            Control::Name | Control::Notes | Control::Readout => Cursor::Text,
            _ => Cursor::Press,
        }
    }
}

/// What the pointer looks like over a control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    /// A vertical drag.
    Drag,
    /// Text to type.
    Text,
    /// A button.
    Press,
}

impl Cursor {
    /// As CSS names it.
    #[must_use]
    pub const fn css(self) -> &'static str {
        match self {
            Cursor::Drag => "ns-resize",
            Cursor::Text => "text",
            Cursor::Press => "pointer",
        }
    }
}

/// A continuous control held: dragged, then let go as one edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drag {
    Volume,
    Pan,
    Width,
    Trim,
    /// A send's level.
    Send(routing::SendId),
}

/// A list a press opens, to pick from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Envelope(Control),
    Input,
    Output,
    PanMode,
    Automation,
    Group,
    Icon,
    Fx,
    Sends,
    /// Where it goes and what it sends, in one.
    Routing,
    /// Every list the strip has, one inside each row: a right press on it.
    Strip,
}

impl Menu {
    /// What a script calls it (`data-strip-list`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Menu::Envelope(_) => "envelope",
            Menu::Input => "input",
            Menu::Output => "output",
            Menu::PanMode => "pan-mode",
            Menu::Automation => "automation",
            Menu::Group => "groups",
            Menu::Icon => "icon",
            Menu::Fx => "fx",
            Menu::Strip => "strip",
            Menu::Sends => "sends",
            Menu::Routing => "routing",
        }
    }
}

/// A value typed over the control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// The fader's readout: a level (`-6`, `-6.5dB`, `+3` relative).
    Volume,
    /// The pan's readout: `C`, `30L`, `30R`.
    Pan,
    /// The trim's readout, dB.
    Trim,
    /// A send's level, as a fader's.
    Send(routing::SendId),
    Name,
    Notes,
}

/// What a press on a control asks the host to do.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum Press {
    /// One edit, now: a button.
    Edit(Edit),
    /// Follow the pointer; one edit on release.
    Hold(Drag),
    /// Open or shut the folder.
    Fold,
    /// Open a list to pick from.
    Open(Menu),
    /// Type a value.
    Type(Entry),
    /// Put out every strip's clip lamp, till the next clip: one clip lights
    /// each strip it goes through.
    ClearClips,
    /// Nothing: the strip has no such thing (the master has no solo).
    Nothing,
}

/// What pressing `control` on `strip` asks for.
#[must_use]
pub fn press(control: Control, strip: &Strip) -> Press {
    let edit = |edit: Option<Edit>| edit.map_or(Press::Nothing, Press::Edit);
    match control {
        Control::Fader => Press::Hold(Drag::Volume),
        Control::Pan => Press::Hold(Drag::Pan),
        Control::Width => Press::Hold(Drag::Width),
        Control::Trim => Press::Hold(Drag::Trim),
        Control::Mute => Press::Edit(gesture::toggle_mute(strip)),
        Control::Solo => edit(gesture::toggle_solo(strip)),
        Control::SoloSafe => edit(gesture::toggle_solo_safe(strip)),
        Control::Arm => edit(gesture::toggle_arm(strip)),
        Control::Monitor => edit(gesture::step_monitoring(strip)),
        Control::Phase => Press::Edit(gesture::toggle_phase(strip)),
        // A track's way out is changed in the list, never by the press: one
        // slip of the hand would take it out of its bus.
        Control::Routing if strip.is_track() => Press::Open(Menu::Routing),
        Control::Routing => Press::Nothing,
        Control::Fx => Press::Open(Menu::Fx),
        Control::Sends => Press::Open(Menu::Sends),
        Control::SendLevel => match &strip.send {
            Some(send) => Press::Hold(Drag::Send(send.id)),
            None => Press::Open(Menu::Sends),
        },
        Control::Input if strip.is_track() => Press::Open(Menu::Input),
        Control::Input => Press::Nothing,
        Control::Output => Press::Open(Menu::Output),
        Control::PanMode => Press::Open(Menu::PanMode),
        Control::Automation => Press::Open(Menu::Automation),
        Control::Group if strip.is_track() => Press::Open(Menu::Group),
        Control::Icon if strip.is_track() => Press::Open(Menu::Icon),
        Control::Group | Control::Icon => Press::Nothing,
        Control::Name if strip.is_track() => Press::Type(Entry::Name),
        Control::Notes if strip.is_track() => Press::Type(Entry::Notes),
        Control::Name | Control::Notes => Press::Nothing,
        Control::Readout => Press::Type(Entry::Volume),
        Control::Folder if strip.is_folder => Press::Fold,
        Control::Folder => Press::Nothing,
        Control::Clip => Press::ClearClips,
    }
}
