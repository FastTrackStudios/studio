//! The library holds together, and `docs/ignition/REFERENCE.md` and
//! `library/factory-inventory.json` are what its files say.
//!
//! `cargo test -p ignition-library tests::reference` fails when either is
//! stale, or when the library changed and `library.json`'s version didn't;
//! `UPDATE_REFERENCE=1` rewrites both (after the version is bumped).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "integration test — see docs/ops/clippy.md"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use crate::layers::Inventory;
use crate::{Band, Library, section_name};
use light_effect_library::Effect;

const ACTIONS: [&str; 5] = ["hit", "fill", "build", "stop", "ending"];
const WEIGHTS: [&str; 3] = ["light", "medium", "heavy"];
const SLOTS: [&str; 4] = ["back", "accent", "front", "hit"];
const FOCUSES: [&str; 5] = ["dark", "silhouette", "ambient", "lead", "all"];
const KINDS: [&str; 8] = ["hit", "fill", "build", "stop", "ending", "transition", "move", "continuous"];
/// Room138's group names: they belong in its venue file and nowhere else.
const ROOM_NAMES: [&str; 5] = ["Tower Lamps", "RockStrips", "Tree Faces", "Wall Bars", "Tower 1"];

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn effects() -> Vec<Effect> {
    let library = light_effect_library::Library::shipped();
    let mut all: Vec<Effect> = library.effects().filter(|e| !e.preset).cloned().collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

fn tags_in_use(effects: &[Effect]) -> BTreeSet<String> {
    effects.iter().flat_map(Effect::selectable_tags).collect()
}

/// The effects a band picks from: any of its tags, at its weight.
fn matches<'a>(band: &Band, effects: &'a [Effect]) -> Vec<&'a str> {
    effects
        .iter()
        .filter(|e| e.weight == band.weight && e.selectable_tags().iter().any(|t| band.any.contains(t)))
        .map(|e| e.name.as_str())
        .collect()
}

#[test]
fn the_library_holds_together() {
    let library = Library::factory().unwrap();
    let effects = effects();
    let tags = tags_in_use(&effects);
    let names: BTreeSet<&str> = effects.iter().map(|e| e.name.as_str()).collect();
    let profile: serde_json::Value = serde_json::from_str(lighting_data::IGNITION_PROFILE).unwrap();
    let colours: BTreeSet<&str> = profile["colors"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["name"].as_str())
        .collect();
    let profile_roles: BTreeSet<&str> = profile["roles"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["name"].as_str())
        .collect();
    let roles: BTreeSet<&str> = library.roles.iter().map(|r| r.id.as_str()).collect();
    let mut bad: Vec<String> = Vec::new();
    let mut need = |ok: bool, what: String| {
        if !ok {
            bad.push(what);
        }
    };
    for role in &library.roles {
        if let Some(p) = &role.profile_role {
            need(
                profile_roles.contains(p.as_str()),
                format!("role {}: profile role {p:?} isn't in the profile", role.id),
            );
        }
        for f in &role.fallback {
            need(roles.contains(f.as_str()), format!("role {}: fallback {f:?} isn't a role", role.id));
        }
    }
    for (id, look) in &library.looks {
        need(
            ["look", "hold", "overlay"].contains(&look.kind.as_str()),
            format!("look {id}: kind {:?}", look.kind),
        );
        need(
            look.level.is_some() == (look.kind == "overlay") && look.level.is_none_or(|l| (0.0..=1.0).contains(&l)),
            format!("look {id}: an overlay, and only an overlay, has a level, 0 to 1"),
        );
        for role in look.roles.keys().chain(look.colour_slots.keys()) {
            need(roles.contains(role.as_str()), format!("look {id}: {role:?} isn't a role"));
        }
        for slot in look.colour_slots.values() {
            need(SLOTS.contains(&slot.as_str()), format!("look {id}: slot {slot:?}"));
        }
        let mut at = -1.0;
        for step in &look.steps {
            need(
                step.at > at && (0.0..=1.0).contains(&step.at),
                format!("look {id}: step {} out of order", step.name),
            );
            at = step.at;
            for role in step.levels.keys() {
                need(
                    roles.contains(role.as_str()),
                    format!("look {id}, step {}: {role:?} isn't a role", step.name),
                );
            }
        }
        need(
            library.presets.contains_key(&look.default_preset),
            format!("look {id}: no preset {:?}", look.default_preset),
        );
        for (key, value) in &look.focus {
            let ok = if key == "default" {
                FOCUSES.contains(&value.as_str())
            } else {
                FOCUSES.contains(&key.as_str())
            };
            need(ok, format!("look {id}: focus {key:?}: {value:?}"));
        }
        for c in &look.continuous {
            need(
                look.steps.iter().any(|s| s.name == c.from),
                format!("look {id}: continuous from {:?}", c.from),
            );
            for t in &c.tags {
                need(tags.contains(t), format!("look {id}: continuous tag {t:?} is on no effect"));
            }
        }
        for (action, bands) in &look.palettes {
            need(ACTIONS.contains(&action.as_str()), format!("look {id}: action {action:?}"));
            for band in bands {
                need(
                    WEIGHTS.contains(&band.weight.as_str()),
                    format!("look {id}: weight {:?}", band.weight),
                );
                need(
                    !matches(band, &effects).is_empty(),
                    format!("look {id}: {action} {:?} {:?} picks no effect", band.weight, band.any),
                );
            }
        }
        for t in look.include.iter().chain(&look.exclude) {
            need(tags.contains(t), format!("look {id}: include/exclude tag {t:?} is on no effect"));
        }
    }
    for (id, preset) in &library.presets {
        let slots: Vec<&str> = preset.slots.keys().map(String::as_str).collect();
        need(slots == ["accent", "back", "front", "hit"], format!("preset {id}: slots {slots:?}"));
        let all = preset
            .slots
            .values()
            .chain(&preset.extra)
            .chain(preset.variants.values().flat_map(BTreeMap::values));
        for colour in all {
            need(
                colours.contains(colour.as_str()),
                format!("preset {id}: colour {colour:?} isn't in the profile"),
            );
        }
    }
    for (id, venue) in &library.venues {
        for role in venue.roles.keys().chain(&venue.missing) {
            need(roles.contains(role.as_str()), format!("venue {id}: {role:?} isn't a role"));
        }
    }
    for (item, used_by) in library.references() {
        let (kind, name) = item.split_once('/').unwrap();
        let ok = match kind {
            "look" => library.looks.contains_key(name),
            "preset" => library.presets.contains_key(name),
            "effect" => names.contains(name),
            _ => false,
        };
        need(ok, format!("{used_by}: {item} isn't in the library"));
    }
    let target_ok = |t: &crate::Target| t.roles.iter().chain(&t.except).all(|r| r == "all" || roles.contains(r.as_str()));
    for (id, plan) in &library.plans {
        for s in &plan.sections {
            if let Some(f) = &s.focus {
                need(FOCUSES.contains(&f.as_str()), format!("plan {id}: focus {f:?}"));
            }
            for t in &s.timed {
                need(
                    t.target.as_ref().is_none_or(target_ok),
                    format!("plan {id}: a target names no role"),
                );
                for tag in t.fx.iter().flat_map(|f| &f.tags) {
                    need(tags.contains(tag), format!("plan {id}: tag {tag:?} is on no effect"));
                }
            }
        }
    }
    for (id, cues) in &library.cues {
        for cue in &cues.cues {
            need(
                cue.target.as_ref().is_none_or(target_ok),
                format!("cues {id}/{}: a target names no role", cue.id),
            );
            for tag in cue.fx.iter().flat_map(|f| &f.tags) {
                need(tags.contains(tag), format!("cues {id}/{}: tag {tag:?} is on no effect", cue.id));
            }
        }
    }
    for (id, a) in &library.actions {
        for b in &a.palettes {
            need(WEIGHTS.contains(&b.weight.as_str()), format!("action {id}: weight {:?}", b.weight));
            for tag in &b.any {
                need(tags.contains(tag), format!("action {id}: tag {tag:?} is on no effect"));
            }
        }
        for b in &a.effects {
            need(WEIGHTS.contains(&b.weight.as_str()), format!("action {id}: weight {:?}", b.weight));
        }
        for name in a.effects.iter().flat_map(|b| &b.names).chain(&a.crash) {
            need(
                names.contains(name.as_str()),
                format!("action {id}: effect {name:?} isn't in the library"),
            );
        }
    }
    for (path, text) in crate::FILES {
        if !path.starts_with("venues/") {
            for name in ROOM_NAMES {
                need(!text.contains(name), format!("{path} names the room138 group {name:?}: use a role"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

fn esc(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

/// The reference, as markdown.
fn reference(library: &Library, effects: &[Effect]) -> String {
    let mut o = String::new();
    let looks = library.looks.values().filter(|l| l.kind == "look").count();
    let overlays = library.looks.values().filter(|l| l.kind == "overlay").count();
    let aliases = effects.iter().filter(|e| e.alias.is_some()).count();
    let portable = effects.iter().filter(|e| e.not_portable.is_none() && e.alias.is_none()).count();
    let _ = writeln!(o, "# Ignition library reference\n");
    let _ = writeln!(
        o,
        "> Generated from the library files by `UPDATE_REFERENCE=1 cargo test -p ignition-library tests::reference`; \
         don't edit it, edit the files. The guide is [README.md](README.md).\n>\n\
         > **Factory library version {}** · {looks} looks, {} holds, {overlays} overlays · {} colour presets · {} effects ({portable} venue-portable) and {aliases} song aliases · \
         {} generic actions · {} roles · {} example venues · {} plans · {} cue files\n",
        library.version(),
        library.looks.len() - looks - overlays,
        library.presets.len(),
        effects.len() - aliases,
        library.actions.len(),
        library.roles.len(),
        library.venues.len(),
        library.plans.len(),
        library.cues.len()
    );
    let _ = writeln!(
        o,
        "Files: looks, presets, roles, venues, plans and cues are `features/lighting/ignition/ignition-library/library/`; \
         effects are `features/lighting/effects/light-effect-library/library/`. Status words: **wired** (the engine plays it \
         today), **data** (stored and checked, documented, not yet read by the engine).\n"
    );

    let _ = writeln!(
        o,
        "## Roles\n\n| Role | Profile role | What it is | Why it matters | Falls back to |\n|---|---|---|---|---|"
    );
    for r in &library.roles {
        let profile = r
            .profile_role
            .as_deref()
            .map_or_else(|| "*(proposed)*".to_owned(), |p| format!("`{p}`"));
        let fb = if r.fallback.is_empty() {
            "— (a finding)".to_owned()
        } else {
            r.fallback.join(" → ")
        };
        let _ = writeln!(o, "| **{}** | {profile} | {} | {} | {fb} |", r.id, esc(&r.about), esc(&r.intent));
    }

    let _ = writeln!(
        o,
        "\n## Looks (data)\n\n| Look | Kind | Energy steps | Opens at focus | Default preset | Used by |\n|---|---|---|---|---|---|"
    );
    for (id, l) in &library.looks {
        let steps: Vec<&str> = l.steps.iter().map(|s| s.name.as_str()).collect();
        let _ = writeln!(
            o,
            "| [{}](#{id}) | {} | {} | {} | {} | {} |",
            l.name,
            l.kind,
            steps.join(" · "),
            l.focus.get("default").map_or("", String::as_str),
            l.default_preset,
            esc(&l.used_by.join("; "))
        );
    }
    let roles: Vec<&str> = library.roles.iter().map(|r| r.id.as_str()).collect();
    for (id, l) in &library.looks {
        let _ = writeln!(o, "\n### {} <a id=\"{id}\"></a>\n\n`looks/{id}.json` · {}\n", l.name, l.kind);
        let _ = writeln!(o, "**Intent.** {}\n\n**When.** {}\n\n**Avoid.** {}\n", l.intent, l.when, l.avoid);
        if let Some(level) = l.level {
            let _ = writeln!(
                o,
                "**Level.** {level}, over whatever plays, whatever the Energy fader and the focus.\n"
            );
        }
        let heads: Vec<String> = l.steps.iter().map(|s| format!("{} ({})", s.name, s.at)).collect();
        let _ = writeln!(o, "| Role | Does | Slot | {} |", heads.join(" | "));
        let _ = writeln!(o, "|---|---|---|{}", "---|".repeat(heads.len()));
        for role in &roles {
            let Some(does) = l.roles.get(*role) else { continue };
            let levels: Vec<String> = l
                .steps
                .iter()
                .map(|s| s.levels.get(*role).map_or_else(|| "·".to_owned(), |v| format!("{v}")))
                .collect();
            let slot = l.colour_slots.get(*role).map_or("", String::as_str);
            let _ = writeln!(o, "| {role} | {} | {slot} | {} |", esc(does), levels.join(" | "));
        }
        let _ = writeln!(
            o,
            "\nSteps: {}\n",
            l.steps
                .iter()
                .map(|s| format!("**{}**: {}", s.name, s.picture))
                .collect::<Vec<_>>()
                .join("; ")
        );
        let _ = writeln!(o, "| Focus | Does |\n|---|---|");
        for f in FOCUSES {
            if let Some(does) = l.focus.get(f) {
                let mark = if l.focus.get("default").is_some_and(|d| d == f) {
                    " (opens here)"
                } else {
                    ""
                };
                let _ = writeln!(o, "| {f}{mark} | {} |", esc(does));
            }
        }
        if !l.continuous.is_empty() {
            let runs: Vec<String> = l
                .continuous
                .iter()
                .map(|c| format!("`{}` on {} from {}", c.tags.join("`/`"), c.roles.join(", "), c.from))
                .collect();
            let _ = writeln!(o, "\nUnder it: {}.", runs.join("; "));
        }
        let bands: Vec<(&String, &Band)> = ACTIONS
            .iter()
            .filter_map(|a| l.palettes.get_key_value(*a))
            .flat_map(|(a, bs)| bs.iter().map(move |b| (a, b)))
            .collect();
        if !bands.is_empty() {
            let _ = writeln!(o, "\n| Action | Energy | Weight | Any of | Picks from |\n|---|---|---|---|---|");
            for (action, b) in bands {
                let picks = matches(b, effects);
                let shown: Vec<&str> = picks.iter().take(6).copied().collect();
                let more = if picks.len() > 6 {
                    format!(" … ({} in all)", picks.len())
                } else {
                    String::new()
                };
                let _ = writeln!(
                    o,
                    "| {action} | {}–{} | {} | {} | {}{more} |",
                    b.energy[0],
                    b.energy[1],
                    b.weight,
                    b.any.join(", "),
                    shown.join(", ")
                );
            }
        }
        let curve: Vec<String> = l.hit_strength.iter().map(|[e, s]| format!("{e}→{s}")).collect();
        let _ = writeln!(o, "\nHit strength by energy: {}.", curve.join(", "));
        if !l.include.is_empty() || !l.exclude.is_empty() {
            let _ = writeln!(o, "Include: {}. Exclude: {}.", or_none(&l.include), or_none(&l.exclude));
        }
    }

    let _ = writeln!(
        o,
        "\n## Generic actions (wired)\n\n`actions/<action>.json`: what each live action plays in a look that has no palette of its own \
         for it, or whose palette finds nothing on the desk. Resolved look → user (`<data dir>/studio/lighting/actions/`) → factory; \
         see the guide's \"The generic actions\".\n\n| Action | Name | Energy | Weight | Tags (any of) | Else plays | Timing | About |\n|---|---|---|---|---|---|---|---|"
    );
    for id in crate::actions::ACTIONS {
        let Some(a) = library.actions.get(id) else { continue };
        let t = &a.timing;
        let timing: Vec<String> = [
            t.decay_beats.map(|v| format!("decay {v} beats")),
            t.length_bars.map(|v| format!("{v} bars")),
            t.ring_beats.map(|v| format!("ring {v} beats")),
            t.settle.map(|v| format!("settle {v}")),
        ]
        .into_iter()
        .flatten()
        .collect();
        let crash = if a.crash.is_empty() {
            String::new()
        } else {
            format!(" Crash: {}.", a.crash.join(", "))
        };
        if a.effects.is_empty() {
            let _ = writeln!(
                o,
                "| {id} | **{}** | all | — | — | (freezes the look) | {} | {}{crash} |",
                a.name,
                timing.join(", "),
                esc(&a.about)
            );
        }
        for (n, b) in a.effects.iter().enumerate() {
            let tags = a
                .palettes
                .iter()
                .find(|p| p.energy == b.energy)
                .map_or_else(String::new, |p| p.any.join(", "));
            let (head, rest) = if n == 0 {
                (
                    format!("| {id} | **{}** ", a.name),
                    format!("{} | {}{crash} |", timing.join(", "), esc(&a.about)),
                )
            } else {
                ("| | ".to_owned(), "| |".to_owned())
            };
            let _ = writeln!(
                o,
                "{head}| {}–{} | {} | {tags} | {} | {rest}",
                b.energy[0],
                b.energy[1],
                b.weight,
                b.names.join(", ")
            );
        }
    }

    for (kind, title) in [("generic", "Colour presets (data)"), ("song", "Song colour presets (data)")] {
        let _ = writeln!(
            o,
            "\n## {title}\n\n| Preset | Back | Accent | Front | Hit | More | Variants | About |\n|---|---|---|---|---|---|---|---|"
        );
        for (id, p) in library.presets.iter().filter(|(_, p)| p.kind == kind) {
            let variants: Vec<String> = p
                .variants
                .iter()
                .map(|(n, s)| format!("{n}: {}", s.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", ")))
                .collect();
            let name = p.song.as_ref().map_or_else(|| p.name.clone(), |s| format!("{} *({s})*", p.name));
            let _ = writeln!(
                o,
                "| **{name}** `{id}` | {} | {} | {} | {} | {} | {} | {} |",
                p.slots["back"],
                p.slots["accent"],
                p.slots["front"],
                p.slots["hit"],
                p.extra.join(", "),
                esc(&variants.join("; ")),
                esc(&p.about)
            );
        }
    }

    let _ = writeln!(o, "\n## Effects (wired: kind, weight and tags select the busk's live FX)\n");
    let _ = writeln!(o, "The hit ladder, light to heavy (the names a look's hit bands pick from):\n");
    for w in WEIGHTS {
        let hits: Vec<&str> = effects
            .iter()
            .filter(|e| e.kind == "hit" && e.weight == w)
            .map(|e| e.name.as_str())
            .collect();
        let _ = writeln!(o, "- **{w}**: {}", hits.join(", "));
    }
    for kind in KINDS {
        let _ = writeln!(
            o,
            "\n### {kind}\n\n| Effect | Weight | Tags | Family | Plays as | Song | Portable | About |\n|---|---|---|---|---|---|---|---|"
        );
        for e in effects.iter().filter(|e| e.kind == kind && e.alias.is_none()) {
            let plays = if e.recipe.is_some() { "recipe" } else { "per frame" };
            let portable = e
                .not_portable
                .as_ref()
                .map_or_else(|| "yes".to_owned(), |why| format!("**not yet**: {}", esc(why)));
            let _ = writeln!(
                o,
                "| {} | {} | {} | {} | {plays} | {} | {portable} | {} |",
                e.name,
                e.weight,
                e.tags.join(", "),
                e.family,
                e.song.as_deref().unwrap_or(""),
                esc(&e.about)
            );
        }
    }

    let _ = writeln!(
        o,
        "\n### Aliases\n\nA song's old name for a library effect, kept so its sessions still play: the effect with that song's \
         settings as defaults. Live palettes never pick an alias; new shows use the effect's own name.\n\n\
         | Alias | Is | Song |\n|---|---|---|"
    );
    for e in effects.iter().filter(|e| e.alias.is_some()) {
        let _ = writeln!(
            o,
            "| {} | {} | {} |",
            e.name,
            e.alias.as_deref().unwrap_or_default(),
            e.song.as_deref().unwrap_or_default()
        );
    }

    let _ = writeln!(
        o,
        "\n## Example venues (data)\n\n| Venue | Has | Lacks | Strobe ceiling | About |\n|---|---|---|---|---|"
    );
    for (id, v) in &library.venues {
        let has: Vec<String> = v.roles.iter().map(|(r, g)| format!("{r}: {}", g.join(", "))).collect();
        let _ = writeln!(
            o,
            "| **{}** `{id}` | {} | {} | {} Hz | {} |",
            v.name,
            esc(&has.join("; ")),
            v.missing.join(", "),
            v.strobe_ceiling_hz,
            esc(&v.about)
        );
    }
    let _ = writeln!(o, "\n## Plans (data, not yet wired)\n");
    for (id, p) in &library.plans {
        let sections: Vec<String> = p.sections.iter().map(|s| format!("{} → {}", section_name(s), s.look)).collect();
        let _ = writeln!(
            o,
            "- **{}** `plans/{id}.json` (preset {}): {} — {}",
            p.song,
            p.preset,
            esc(&p.about),
            sections.join(", ")
        );
    }
    let _ = writeln!(o, "\n## Intent cues (data, not yet wired)\n");
    for (id, c) in &library.cues {
        let ids: Vec<&str> = c.cues.iter().map(|q| q.id.as_str()).collect();
        let _ = writeln!(
            o,
            "- **{}** `cues/{id}.json`: {} — {} cues: {}",
            c.song,
            esc(&c.about),
            ids.len(),
            ids.join(", ")
        );
    }
    o
}

fn or_none(list: &[String]) -> String {
    if list.is_empty() { "none".to_owned() } else { list.join(", ") }
}

/// The factory inventory: every library file and every effect file.
fn inventory(library: &Library) -> Inventory {
    let files = crate::FILES
        .iter()
        .copied()
        .filter(|(p, _)| *p != "library.json")
        .chain(light_effect_library::shipped::FILES.iter().copied());
    Inventory::of(library.version(), files)
}

#[test]
fn the_reference_and_the_inventory_are_current() {
    let library = Library::factory().unwrap();
    let update = std::env::var_os("UPDATE_REFERENCE").is_some();
    let doc = crate_dir().join("../../../../docs/ignition/REFERENCE.md");
    let made = reference(&library, &effects());

    let inventory_path = crate_dir().join("library/factory-inventory.json");
    let now = inventory(&library);
    let was: Option<Inventory> = std::fs::read_to_string(&inventory_path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    if let Some(was) = &was {
        let changes = crate::layers::update(was, &now);
        assert!(
            changes.is_empty() || was.version != now.version,
            "the library changed ({} added, {} changed, {} removed) but library.json's version is still {}: bump it",
            changes.added.len(),
            changes.changed.len(),
            changes.removed.len(),
            now.version
        );
    }
    if update {
        std::fs::create_dir_all(doc.parent().unwrap()).unwrap();
        std::fs::write(&doc, &made).unwrap();
        std::fs::write(&inventory_path, serde_json::to_string_pretty(&now).unwrap() + "\n").unwrap();
        return;
    }
    assert!(
        was.as_ref() == Some(&now),
        "library/factory-inventory.json is stale: UPDATE_REFERENCE=1 cargo test -p ignition-library tests::reference"
    );
    let on_disk = std::fs::read_to_string(&doc).unwrap_or_default();
    assert!(
        on_disk == made,
        "docs/ignition/REFERENCE.md is stale: UPDATE_REFERENCE=1 cargo test -p ignition-library tests::reference"
    );
}
