extern crate std;
use std::{string::ToString, vec, vec::Vec};

use effect_chains::old::{ChainSlots, EffectId, Slot};
use mix_snapshot::{SnapshotAction, differences};
use mixer::Mixer;
use routing::{Routing, Send};
use track::{Track, Tracks};

use super::{MixVariantAction::*, *};

fn t(n: u64) -> TrackId {
    TrackId(n)
}

fn g(n: u64) -> VariantGroupId {
    VariantGroupId(n)
}

fn v(n: u64) -> VariantId {
    VariantId(n)
}

/// Drums (1) holds kick (2) and snare (3); bass (4) sends to a bus (5).
/// An EQ on the kick.
#[derive(Debug, Clone, PartialEq)]
struct Song {
    tracks: Tracks,
    mixer: Mixer,
    routing: Routing,
    effects: effect_chains::EffectChains,
    snapshots: MixSnapshots,
}

impl Song {
    fn new() -> Song {
        let in_drums = |n| Track {
            parent: Some(t(1)),
            ..Track::new(t(n), "t")
        };
        let tracks = Tracks::from_tracks([
            Track::new(t(1), "Drums"),
            in_drums(2),
            in_drums(3),
            Track::new(t(4), "Bass"),
            Track::new(t(5), "Bus"),
        ]);
        let eq = Slot {
            params: [ParamValue { index: 0, value: 0.25 }].to_vec(),
            ..Slot::new(BlockId(1), EffectId::new("clap:fts.eq"), "EQ")
        };
        let fx = [ChainSlots {
            chain: Chain::Track(t(2)),
            slots: [eq].to_vec(),
        }]
        .to_vec();
        let effects = effect_chains::slots::chains_of(&fx, |_| true);
        let routing = Routing::from_parts([Send::to_track(SendId(1), t(4), t(5))], [], &tracks);
        Song {
            tracks,
            mixer: Mixer::default(),
            routing,
            effects,
            snapshots: MixSnapshots::default(),
        }
    }

    fn mix(&self) -> Mix<'_> {
        Mix {
            tracks: &self.tracks,
            mixer: &self.mixer,
            routing: &self.routing,
            effects: &self.effects,
        }
    }

    fn run(&mut self, changes: &[Change]) {
        for change in changes {
            match change {
                Change::Mixer(action) => self.mixer = self.mixer.apply(&self.tracks, action).expect("allowed"),
                Change::Routing(action) => self.routing = self.routing.apply(&self.tracks, action).expect("allowed"),
                Change::Effects(action) => self.effects = self.effects.apply(action, |_| true).expect("allowed"),
            }
        }
    }

    /// `action` on `variants`, its changes run: silent, then the keep.
    fn act(&mut self, variants: &MixVariants, action: &MixVariantAction) -> Result<MixVariants, MixVariantError> {
        let outcome = variants.apply(action, self.mix(), &self.snapshots)?;
        self.run(&outcome.silent.changes);
        if let Some(put) = outcome.then {
            let recalled = recall(&put.snapshot, Some(&put.only), self.mix());
            self.run(&recalled.changes);
        }
        Ok(outcome.variants)
    }

    fn gain(&self, track: u64) -> f64 {
        self.mixer.strip(t(track)).gain
    }
}

fn create(scope: Option<&[u64]>) -> MixVariantAction {
    CreateMixVariantGroup {
        id: g(1),
        name: "kick".into(),
        note: "how loud the kick".into(),
        scope: scope.map(|scope| scope.iter().map(|n| t(*n)).collect()),
        only: Some([Category::Volume].into()),
        again: false,
    }
}

fn add(id: u64, name: &str, kick_gain: f64) -> MixVariantAction {
    AddMixVariant {
        group: None,
        id: v(id),
        name: name.into(),
        note: String::new(),
        measurements: String::new(),
        from: VariantBase::Mix,
        set: vec![VariantChange::Strip {
            track: t(2),
            gain: Some(kick_gain),
            nudge_db: None,
            pan: None,
            muted: None,
            soloed: None,
            inverted: None,
        }],
    }
}

/// A drums group with variants loud (10, kick 2) and soft (11, kick 0.5).
fn two(song: &mut Song) -> MixVariants {
    let mut variants = song.act(&MixVariants::default(), &create(Some(&[1]))).unwrap();
    variants = song.act(&variants, &add(10, "loud", 2.0)).unwrap();
    song.act(&variants, &add(11, "soft", 0.5)).unwrap()
}

fn switch(to: Which) -> MixVariantAction {
    SwitchMixVariant { group: None, to }
}

#[test]
fn create_starts_an_active_group_with_its_scope_and_categories() {
    let mut song = Song::new();
    let variants = song.act(&MixVariants::default(), &create(Some(&[1]))).unwrap();
    let group = variants.get(g(1)).unwrap();
    assert_eq!(
        (variants.active, group.only.clone(), group.note.as_str()),
        (Some(g(1)), [Category::Volume].into(), "how loud the kick")
    );
}

#[test]
fn create_is_refused_for_a_bad_name_a_taken_one_a_taken_id_or_a_missing_track() {
    let mut song = Song::new();
    let variants = song.act(&MixVariants::default(), &create(None)).unwrap();
    for name in ["", "a:b", "a/b", "Current"] {
        let action = CreateMixVariantGroup {
            id: g(2),
            name: name.into(),
            note: String::new(),
            scope: None,
            only: None,
            again: false,
        };
        assert_eq!(song.act(&variants, &action), Err(MixVariantError::BadGroupName), "{name:?}");
    }
    let again = |id, again| CreateMixVariantGroup {
        id: g(id),
        name: "kick".into(),
        note: String::new(),
        scope: None,
        only: None,
        again,
    };
    assert_eq!(song.act(&variants, &again(2, false)), Err(MixVariantError::GroupNameTaken));
    assert_eq!(song.act(&variants, &again(1, true)), Err(MixVariantError::GroupExists { id: g(1) }));
    let replaced = song.act(&variants, &again(2, true)).unwrap();
    assert_eq!(replaced.all().map(|(id, _)| id).collect::<Vec<_>>(), [g(2)], "again replaces it");
    let missing = CreateMixVariantGroup {
        id: g(3),
        name: "x".into(),
        note: String::new(),
        scope: Some([t(9)].into()),
        only: None,
        again: false,
    };
    assert_eq!(song.act(&variants, &missing), Err(MixVariantError::NoSuchTrack { track: t(9) }));
}

#[test]
fn add_makes_a_scoped_copy_and_never_touches_the_live_mix() {
    let mut song = Song::new();
    let variants = two(&mut song);
    let group = variants.get(g(1)).unwrap();
    let loud = group.variant(v(10)).unwrap();
    assert_eq!(loud.mix.strips[&t(2)].gain, 2.0);
    assert_eq!(
        loud.mix.strips.keys().copied().collect::<Vec<_>>(),
        [t(1), t(2), t(3)],
        "the drums and what's in them"
    );
    assert_eq!(loud.mix.only, [Category::Volume].into());
    assert_eq!(song.gain(2), 1.0, "the live mix is as it was");
}

#[test]
fn add_from_a_snapshot_or_a_variant_names_its_parent() {
    let mut song = Song::new();
    let (snapshots, _) = song
        .snapshots
        .apply(
            &SnapshotAction::TakeSnapshot {
                id: SnapshotId(7),
                name: "before".into(),
                scope: None,
                only: None,
                parent: None,
            },
            song.mix(),
        )
        .unwrap();
    song.snapshots = snapshots;
    let variants = two(&mut song);
    assert_eq!(
        variants.get(g(1)).unwrap().variant(v(10)).unwrap().parent,
        Some(Parent::Snapshot(SnapshotId(7))),
        "the head"
    );
    let from = |from| AddMixVariant {
        group: None,
        id: v(12),
        name: "again".into(),
        note: String::new(),
        measurements: String::new(),
        from,
        set: Vec::new(),
    };
    let added = song.act(&variants, &from(VariantBase::Variant { group: g(1), id: v(11) })).unwrap();
    let again = added.get(g(1)).unwrap().variant(v(12)).unwrap();
    assert_eq!(
        (again.parent, again.mix.strips[&t(2)].gain),
        (
            Some(Parent::Variant {
                group: g(1),
                variant: v(11)
            }),
            0.5
        )
    );
    let snapshot = song.act(&variants, &from(VariantBase::Snapshot { id: SnapshotId(7) })).unwrap();
    let copy = &snapshot.get(g(1)).unwrap().variant(v(12)).unwrap().mix;
    assert!(
        copy.master.is_none() && !copy.strips.contains_key(&t(4)),
        "cut to the group's scope"
    );
    assert_eq!(
        song.act(&variants, &from(VariantBase::Snapshot { id: SnapshotId(8) })),
        Err(MixVariantError::NoSuchSnapshot { id: SnapshotId(8) })
    );
    assert_eq!(
        song.act(&variants, &from(VariantBase::Variant { group: g(1), id: v(99) })),
        Err(MixVariantError::NoSuchVariant { id: v(99) })
    );
}

#[test]
fn add_again_by_name_replaces_it_keeping_its_id_and_votes() {
    let mut song = Song::new();
    let mut variants = two(&mut song);
    variants = song
        .act(
            &variants,
            &RateMixVariant {
                group: None,
                variant: Some(Which::Variant { id: v(10) }),
                stars: Some(4),
                pick: None,
                comment: None,
            },
        )
        .unwrap();
    variants = song.act(&variants, &add(12, "loud", 3.0)).unwrap();
    let group = variants.get(g(1)).unwrap();
    let loud = group.variant(v(10)).unwrap();
    assert_eq!((group.variants.len(), loud.stars, loud.mix.strips[&t(2)].gain), (2, 4, 3.0));
}

#[test]
fn add_is_refused_for_a_bad_name_a_taken_id_no_group_or_what_the_copy_lacks() {
    let mut song = Song::new();
    let variants = two(&mut song);
    assert_eq!(song.act(&variants, &add(12, "a/b", 1.0)), Err(MixVariantError::BadVariantName));
    assert_eq!(
        song.act(&variants, &add(10, "other", 1.0)),
        Err(MixVariantError::VariantExists { id: v(10) })
    );
    assert_eq!(
        song.act(&MixVariants::default(), &add(1, "x", 1.0)),
        Err(MixVariantError::NoActiveGroup)
    );
    let set = |change| AddMixVariant {
        group: Some(g(1)),
        id: v(12),
        name: "x".into(),
        note: String::new(),
        measurements: String::new(),
        from: VariantBase::Mix,
        set: vec![change],
    };
    let bass = VariantChange::Strip {
        track: t(4),
        gain: Some(1.0),
        nudge_db: None,
        pan: None,
        muted: None,
        soloed: None,
        inverted: None,
    };
    assert_eq!(
        song.act(&variants, &set(bass)),
        Err(MixVariantError::NotInVariant { what: Held::Track(t(4)) })
    );
    let send = VariantChange::Send {
        id: SendId(1),
        gain: None,
        nudge_db: Some(-6.0),
        pan: None,
        muted: None,
    };
    assert_eq!(
        song.act(&variants, &set(send)),
        Err(MixVariantError::NotInVariant {
            what: Held::Send(SendId(1))
        })
    );
    let loud = VariantChange::Strip {
        track: t(2),
        gain: Some(9.0),
        nudge_db: None,
        pan: None,
        muted: None,
        soloed: None,
        inverted: None,
    };
    assert_eq!(song.act(&variants, &set(loud)), Err(MixVariantError::GainOutOfRange { gain: 9.0 }));
    let mut wrong = add(12, "x", 1.0);
    if let AddMixVariant { group, .. } = &mut wrong {
        *group = Some(g(5));
    }
    assert_eq!(song.act(&variants, &wrong), Err(MixVariantError::NoSuchGroup { id: g(5) }));
}

#[test]
fn a_change_sets_sends_and_effects_in_the_copy() {
    let mut song = Song::new();
    let variants = song
        .act(
            &MixVariants::default(),
            &CreateMixVariantGroup {
                id: g(1),
                name: "all".into(),
                note: String::new(),
                scope: None,
                only: None,
                again: false,
            },
        )
        .unwrap();
    let added = song
        .act(
            &variants,
            &AddMixVariant {
                group: None,
                id: v(1),
                name: "x".into(),
                note: String::new(),
                measurements: String::new(),
                from: VariantBase::Mix,
                set: vec![
                    VariantChange::Send {
                        id: SendId(1),
                        gain: None,
                        nudge_db: Some(6.0),
                        pan: Some(3.0),
                        muted: Some(true),
                    },
                    VariantChange::Effect {
                        id: BlockId(1),
                        enabled: Some(false),
                        params: vec![ParamValue { index: 2, value: 0.75 }, ParamValue { index: 0, value: 0.5 }],
                    },
                ],
            },
        )
        .unwrap();
    let copy = &added.get(g(1)).unwrap().variant(v(1)).unwrap().mix;
    let send = &copy.sends[0];
    assert!((send.gain - 1.995_262_314_968_879_6).abs() < 1e-12, "+6 dB: {}", send.gain);
    assert_eq!((send.pan, send.muted), (1.0, true), "pan is clamped");
    let eq = &copy.fx[&BlockId(1)];
    assert_eq!(
        (eq.enabled, eq.params.clone()),
        (false, BTreeMap::from([("0".into(), 0.5), ("2".into(), 0.75)]))
    );
}

#[test]
fn switch_begins_the_audition_and_puts_the_variant_on() {
    let mut song = Song::new();
    let variants = two(&mut song);
    let switched = song.act(&variants, &switch(Which::Variant { id: v(11) })).unwrap();
    let group = switched.get(g(1)).unwrap();
    assert_eq!((song.gain(2), group.playing()), (0.5, Some(v(11))));
    assert_eq!(
        group.audition.as_ref().unwrap().before.strips[&t(2)].gain,
        1.0,
        "the mix before is kept"
    );
}

#[test]
fn next_and_previous_go_round_in_label_order() {
    let mut song = Song::new();
    let mut variants = two(&mut song);
    variants = song.act(&variants, &switch(Which::Previous)).unwrap();
    assert_eq!(
        variants.get(g(1)).unwrap().playing(),
        Some(v(11)),
        "from none, previous is the last"
    );
    variants = song.act(&variants, &switch(Which::Next)).unwrap();
    assert_eq!(
        (variants.get(g(1)).unwrap().playing(), song.gain(2)),
        (Some(v(10)), 2.0),
        "round to the first"
    );
    variants = song.act(&variants, &switch(Which::Label { label: 1 })).unwrap();
    assert_eq!(variants.get(g(1)).unwrap().playing(), Some(v(11)));
}

#[test]
fn switch_is_refused_with_no_variants_or_no_such_label() {
    let mut song = Song::new();
    let empty = song.act(&MixVariants::default(), &create(None)).unwrap();
    assert_eq!(song.act(&empty, &switch(Which::Next)), Err(MixVariantError::NoVariants));
    let variants = two(&mut song);
    assert_eq!(
        song.act(&variants, &switch(Which::Label { label: 2 })),
        Err(MixVariantError::NoSuchLabel { label: 2 })
    );
    assert_eq!(
        song.act(&variants, &switch(Which::Variant { id: v(3) })),
        Err(MixVariantError::NoSuchVariant { id: v(3) })
    );
}

#[test]
fn rate_votes_one_pick_and_comments() {
    let mut song = Song::new();
    let mut variants = two(&mut song);
    variants = song.act(&variants, &switch(Which::Variant { id: v(10) })).unwrap();
    let rate = |variant, stars, pick, comment: Option<&str>| RateMixVariant {
        group: None,
        variant,
        stars,
        pick,
        comment: comment.map(ToString::to_string),
    };
    variants = song.act(&variants, &rate(None, Some(5), Some(true), Some(" punchy "))).unwrap();
    variants = song
        .act(&variants, &rate(Some(Which::Variant { id: v(11) }), None, Some(true), Some("  ")))
        .unwrap();
    let group = variants.get(g(1)).unwrap();
    let loud = group.variant(v(10)).unwrap();
    assert_eq!(
        (loud.stars, loud.picked, loud.comments.clone()),
        (5, false, vec!["punchy".to_string()]),
        "one pick"
    );
    assert_eq!((group.picked(), group.variant(v(11)).unwrap().comments.len()), (Some(v(11)), 0));
}

#[test]
fn rate_is_refused_past_five_stars_or_with_nothing_playing() {
    let mut song = Song::new();
    let variants = two(&mut song);
    let rate = |variant, stars| RateMixVariant {
        group: None,
        variant,
        stars,
        pick: None,
        comment: None,
    };
    assert_eq!(
        song.act(&variants, &rate(Some(Which::Label { label: 0 }), Some(6))),
        Err(MixVariantError::StarsOutOfRange { stars: 6 })
    );
    assert_eq!(song.act(&variants, &rate(None, Some(1))), Err(MixVariantError::NothingPlaying));
}

#[test]
fn blind_shuffles_by_seed_and_hides_names_until_revealed() {
    let mut song = Song::new();
    let mut variants = two(&mut song);
    for n in 12..16 {
        variants = song.act(&variants, &add(n, &n.to_string(), 1.0)).unwrap();
    }
    let blind = |seed| SetMixVariantsBlind {
        group: None,
        on: true,
        seed,
    };
    let a = song.act(&variants, &blind(42)).unwrap();
    let b = song.act(&variants, &blind(42)).unwrap();
    let order = a.get(g(1)).unwrap().in_label_order();
    assert_eq!(order, b.get(g(1)).unwrap().in_label_order(), "a seed shuffles alike");
    assert_ne!(order, variants.get(g(1)).unwrap().in_label_order());
    let read = a.redacted();
    let shown = read.get(g(1)).unwrap();
    assert!(
        shown
            .variants
            .iter()
            .all(|variant| variant.name.is_empty() && variant.mix.strips.is_empty())
    );
    assert_eq!(
        shown.variants.iter().map(|variant| variant.id).collect::<Vec<_>>(),
        order,
        "in label order"
    );
    let revealed = song.act(&a, &RevealMixVariants { group: None }).unwrap();
    assert_eq!(revealed.redacted(), revealed, "revealed: nothing hidden");
    assert_eq!(revealed.get(g(1)).unwrap().in_label_order(), order, "the labels are kept");
    let off = song
        .act(
            &a,
            &SetMixVariantsBlind {
                group: None,
                on: false,
                seed: 0,
            },
        )
        .unwrap();
    assert!(off.get(g(1)).unwrap().blind.is_none());
}

#[test]
fn a_variant_added_while_blind_takes_the_next_label() {
    let mut song = Song::new();
    let mut variants = two(&mut song);
    variants = song
        .act(
            &variants,
            &SetMixVariantsBlind {
                group: None,
                on: true,
                seed: 3,
            },
        )
        .unwrap();
    variants = song.act(&variants, &add(12, "third", 1.0)).unwrap();
    assert_eq!(variants.get(g(1)).unwrap().label_of(v(12)), Some(2));
}

#[test]
fn reveal_is_refused_when_not_blind() {
    let mut song = Song::new();
    let variants = two(&mut song);
    assert_eq!(
        song.act(&variants, &RevealMixVariants { group: None }),
        Err(MixVariantError::NotBlind)
    );
}

#[test]
fn trims_bring_each_down_to_the_quietest() {
    let (target, trims) = trims(&[Some(-14.0), None, Some(-18.0), Some(f64::NAN)]);
    assert_eq!((target, trims), (Some(-18.0), vec![-4.0, 0.0, 0.0, 0.0]));
    assert!((db_to_gain(-6.0) - 0.501_187_233_627_272_2).abs() < 1e-12);
    assert!((db_to_gain(20.0) - 10.0).abs() < 1e-12);
    assert_eq!((db_to_gain(0.0), db_to_gain(f64::NEG_INFINITY)), (1.0, 0.0));
}

#[test]
fn loudness_trims_the_roots_while_auditioning_and_unmatching_takes_it_off() {
    let mut song = Song::new();
    let mut variants = two(&mut song);
    variants = song.act(&variants, &switch(Which::Variant { id: v(10) })).unwrap();
    let lufs = [(v(10), Some(-14.0)), (v(11), Some(-20.0))].into();
    variants = song.act(&variants, &SetMixVariantLoudness { group: None, lufs }).unwrap();
    let group = variants.get(g(1)).unwrap();
    assert_eq!((group.matched, group.variant(v(10)).unwrap().trim_db), (true, -6.0));
    assert!(
        (song.mixer.strip(t(1)).gain - db_to_gain(-6.0)).abs() < 1e-12,
        "the drums folder is trimmed"
    );
    assert_eq!(song.gain(2), 2.0, "the variant's own fader is its own");
    variants = song.act(&variants, &switch(Which::Variant { id: v(11) })).unwrap();
    assert!((song.mixer.strip(t(1)).gain - 1.0).abs() < 1e-12, "the quietest has no trim");
    variants = song.act(&variants, &switch(Which::Variant { id: v(10) })).unwrap();
    song.act(&variants, &UnmatchMixVariants { group: None }).unwrap();
    assert!((song.mixer.strip(t(1)).gain - 1.0).abs() < 1e-12, "unmatched, the trim is off");
}

#[test]
fn loudness_is_refused_for_a_variant_not_in_the_group() {
    let mut song = Song::new();
    let variants = two(&mut song);
    let lufs = [(v(3), Some(-14.0))].into();
    assert_eq!(
        song.act(&variants, &SetMixVariantLoudness { group: None, lufs }),
        Err(MixVariantError::NoSuchVariant { id: v(3) })
    );
}

#[test]
fn keep_puts_the_mix_before_back_silently_then_the_winner_as_a_step() {
    let mut song = Song::new();
    let mut variants = two(&mut song);
    variants = song
        .act(
            &variants,
            &SetMixVariantsBlind {
                group: None,
                on: true,
                seed: 9,
            },
        )
        .unwrap();
    variants = song.act(&variants, &switch(Which::Variant { id: v(10) })).unwrap();
    variants = song
        .act(
            &variants,
            &RateMixVariant {
                group: None,
                variant: Some(Which::Variant { id: v(11) }),
                stars: None,
                pick: Some(true),
                comment: None,
            },
        )
        .unwrap();
    let outcome = variants
        .apply(
            &KeepMixVariant {
                group: None,
                variant: None,
            },
            song.mix(),
            &song.snapshots,
        )
        .unwrap();
    assert_eq!(
        outcome.silent.changes,
        vec![Change::Mixer(MixerAction::SetVolume {
            id: t(2).into(),
            gain: 1.0
        })],
        "before, back"
    );
    let put = outcome.then.clone().unwrap();
    assert_eq!(
        (put.snapshot.strips[&t(2)].gain, put.only),
        (0.5, [Category::Volume].into()),
        "the pick"
    );
    let kept = song
        .act(
            &variants,
            &KeepMixVariant {
                group: None,
                variant: None,
            },
        )
        .unwrap();
    let group = kept.get(g(1)).unwrap();
    assert_eq!(
        (song.gain(2), group.kept, group.audition.is_none(), group.hidden()),
        (0.5, Some(v(11)), true, false)
    );
}

#[test]
fn keep_is_refused_with_nothing_picked_or_playing() {
    let mut song = Song::new();
    let variants = two(&mut song);
    assert_eq!(
        song.act(
            &variants,
            &KeepMixVariant {
                group: None,
                variant: None
            }
        ),
        Err(MixVariantError::NothingToKeep)
    );
}

#[test]
fn end_puts_the_mix_back_and_drop_deletes_the_group() {
    let mut song = Song::new();
    let mut variants = two(&mut song);
    variants = song.act(&variants, &switch(Which::Variant { id: v(10) })).unwrap();
    let ended = song.act(&variants, &EndMixVariants { group: None, drop: false }).unwrap();
    let group = ended.get(g(1)).unwrap();
    assert_eq!((song.gain(2), group.ended, group.audition.is_none()), (1.0, true, true));
    let dropped = song.act(&ended, &EndMixVariants { group: None, drop: true }).unwrap();
    assert_eq!((dropped.all().count(), dropped.active), (0, None));
    assert_eq!(
        song.act(&dropped, &EndMixVariants { group: None, drop: false }),
        Err(MixVariantError::NoActiveGroup)
    );
}

#[test]
fn set_active_names_a_group_that_is_there() {
    let mut song = Song::new();
    let variants = two(&mut song);
    let none = MixVariants {
        active: None,
        ..variants.clone()
    };
    assert_eq!(
        song.act(&none, &SetActiveMixVariantGroup { group: g(1) }).unwrap().active,
        Some(g(1))
    );
    assert_eq!(
        song.act(&variants, &SetActiveMixVariantGroup { group: g(4) }),
        Err(MixVariantError::NoSuchGroup { id: g(4) })
    );
}

#[test]
fn building_actions_make_the_same_groups_and_restore_refuses_a_taken_one() {
    let mut song = Song::new();
    let mut variants = two(&mut song);
    variants = song
        .act(
            &variants,
            &SetMixVariantsBlind {
                group: None,
                on: true,
                seed: 5,
            },
        )
        .unwrap();
    let mut built = MixVariants::default();
    for action in variants.building_actions() {
        built = song.act(&built, &action).unwrap();
    }
    assert_eq!(built, variants);
    let again = &variants.building_actions()[0];
    assert_eq!(song.act(&built, again), Err(MixVariantError::GroupExists { id: g(1) }));
    if let RestoreMixVariantGroup { group, .. } = again {
        let other = RestoreMixVariantGroup {
            id: g(2),
            group: group.clone(),
            active: false,
        };
        assert_eq!(song.act(&built, &other), Err(MixVariantError::GroupNameTaken));
        let renamed = RestoreMixVariantGroup {
            id: g(2),
            group: VariantGroup {
                name: "other".into(),
                ..group.clone()
            },
            active: false,
        };
        assert_eq!(song.act(&built, &renamed), Err(MixVariantError::VariantExists { id: v(10) }));
        let bad = RestoreMixVariantGroup {
            id: g(2),
            group: VariantGroup::new("a:b"),
            active: false,
        };
        assert_eq!(song.act(&built, &bad), Err(MixVariantError::BadGroupName));
    }
}

#[test]
fn from_parts_keeps_each_id_once_and_fixes_a_blind_order() {
    let mut song = Song::new();
    let variants = two(&mut song);
    let mut group = variants.get(g(1)).unwrap().clone();
    group.blind = Some(Blind {
        order: vec![v(11), v(11), v(99)],
        revealed: false,
    });
    let merged = MixVariants::from_parts([(g(1), group.clone()), (g(1), VariantGroup::new("dup")), (g(2), group)], Some(g(7)));
    assert_eq!(merged.all().count(), 2);
    assert_eq!(merged.get(g(1)).unwrap().in_label_order(), [v(11), v(10)]);
    assert!(merged.get(g(2)).unwrap().variants.is_empty(), "a variant id in one group only");
    assert_eq!(merged.active, None);
}

#[test]
fn labels_count_like_columns() {
    assert_eq!([label(0), label(25), label(26), label(27)], ["A", "Z", "AA", "AB"]);
    assert_eq!(
        [label_number("A"), label_number("ab"), label_number("z"), label_number("1")],
        [Some(0), Some(27), Some(25), None]
    );
}

#[test]
fn a_kept_variant_and_the_mix_agree() {
    let mut song = Song::new();
    let variants = two(&mut song);
    song.act(
        &variants,
        &KeepMixVariant {
            group: None,
            variant: Some(Which::Label { label: 0 }),
        },
    )
    .unwrap();
    let loud = &variants.get(g(1)).unwrap().variant(v(10)).unwrap().mix;
    let now = capture("now".into(), Some(&[t(1)].into()), Some(&loud.only), song.mix());
    assert!(differences(loud, &now, None).is_empty());
}

#[test]
fn actions_read_as_json() {
    let action: MixVariantAction = serde_json::from_str(r#"{"action": "switch_mix_variant", "to": {"which": "next"}}"#).unwrap();
    assert_eq!(action, switch(Which::Next));
    assert!(serde_json::to_string(&action_schema()).unwrap().contains("keep_mix_variant"));
}

#[test]
fn compare_mixes_a_variant_a_snapshot_and_the_mix_as_it_stands() {
    use mix_snapshot::{Difference, Subject};
    let mut song = Song::new();
    let variants = two(&mut song);
    let (snapshots, _) = song
        .snapshots
        .apply(
            &SnapshotAction::TakeSnapshot {
                id: SnapshotId(7),
                name: "now".into(),
                scope: None,
                only: None,
                parent: None,
            },
            song.mix(),
        )
        .unwrap();
    song.snapshots = snapshots;
    let compare = |a, b| MixReadAction::CompareMixes { a, b, only: None }.answer(&variants, &song.snapshots, song.mix());
    let loud = MixRef::Variant { group: g(1), id: v(10) };
    let kick = Difference {
        category: Category::Volume,
        subject: Subject::Strip(t(2).into()),
    };
    assert_eq!(
        compare(loud, MixRef::Current).unwrap(),
        [kick],
        "against the mix as it stands, in the variant's scope"
    );
    assert_eq!(compare(loud, MixRef::Snapshot { id: SnapshotId(7) }).unwrap(), [kick]);
    assert_eq!(compare(MixRef::Current, MixRef::Snapshot { id: SnapshotId(7) }).unwrap(), []);
    assert_eq!(
        compare(MixRef::Snapshot { id: SnapshotId(8) }, MixRef::Current),
        Err(MixVariantError::NoSuchSnapshot { id: SnapshotId(8) })
    );
    assert_eq!(
        compare(MixRef::Variant { group: g(2), id: v(10) }, MixRef::Current),
        Err(MixVariantError::NoSuchGroup { id: g(2) })
    );
    assert_eq!(
        compare(MixRef::Variant { group: g(1), id: v(3) }, MixRef::Current),
        Err(MixVariantError::NoSuchVariant { id: v(3) })
    );
    assert!(serde_json::to_string(&read_action_schema()).unwrap().contains("compare_mixes"));
}

#[test]
fn variant_loudness_reads_its_own_json_keys() {
    let action = MixVariantAction::SetMixVariantLoudness {
        group: None,
        lufs: alloc::collections::BTreeMap::from([(VariantId(2), Some(-14.5)), (VariantId(u64::MAX), None)]),
    };
    let text = serde_json::to_string(&action).unwrap();
    assert_eq!(serde_json::from_str::<MixVariantAction>(&text).unwrap(), action);
    let bad = text.replace("\"2\"", "\"bad\"");
    assert!(serde_json::from_str::<MixVariantAction>(&bad).is_err());
}
