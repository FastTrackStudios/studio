//! A song's notes, read and written by an agent, through what every app of
//! the family already shares, with no store of its own (docs/signal/mcp.md,
//! "Song notes"):
//!
//! - **the song's own notes**: `Song.notes` in its `.song` file in the
//!   library (the `song` contract; the gig-prep text FastTrackStudio shows,
//!   "Capo 2 for the acoustic. Break after the bridge."), written with
//!   `library.put_song`;
//! - **notes anchored to a place** in the song: the session's points of
//!   interest (`marker`'s `PointOfInterest`: seconds, a note, done), written
//!   with `points_of_interest.*`. A note says where by a section (and its
//!   nth), a bar and beat or seconds; read back, each has its section,
//!   bar and beat.
//!
//! Two tools, one shape in every app (Session's, Signal's, Ignition's):
//! `song_notes.read` and `song_notes.write`. Each is the table's own
//! actions, so undo, refusals and every window see what a press would.

use std::sync::Arc;

use architect_surface::{Class, Effect, Fault, Op, Retry, Surface, Value};
use marker::{MarkId, PointOfInterest};
use serde_json::json;

/// The notes lens over `inner`, the action surface (and, when the app has
/// one, `studio.use_song`, so the song pointed at is the song asked about).
pub struct Notes {
    inner: Arc<dyn Surface>,
    ops: Vec<Op>,
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

fn place_schema() -> Value {
    json!({
        "description": "Where the note is anchored: {\"section\": \"Verse\", \"nth\": 2} (the 2nd Verse's start; nth defaults to 1), {\"bar\": 33, \"beat\": 2} or {\"seconds\": 30.5}. None: the note is the song's own.",
        "type": "object",
        "properties": {
            "section": { "type": "string" }, "nth": { "type": "integer", "minimum": 1 },
            "bar": { "type": "integer", "minimum": 1 }, "beat": { "type": "number", "minimum": 1 },
            "seconds": { "type": "number", "minimum": 0 },
        },
    })
}

impl Notes {
    #[must_use]
    pub fn new(inner: Arc<dyn Surface>) -> Notes {
        let song = json!({ "description": "The song's title in the library, for its own notes; none: the song this connection points at (studio_use_song).", "type": "string" });
        let ops = vec![
            Op::new(
                "song_notes.read",
                Effect::Reads,
                "A song's notes: its own (`song`: the title and the notes text, from the library's song file) and the ones anchored to a place in it (`anchored`: each with its id, text, done, and where: seconds, bar, beat and section with its nth), in time order.",
                object(json!({ "song": song }), &[]),
            ),
            Op::new(
                "song_notes.write",
                Effect::Changes,
                "Save a note for a song. With `at`, a note anchored there (a section's start, a bar and beat, seconds): added, or with `id` (from song_notes.read) its text, its place or `done` changed; `remove: true` with `id` takes it away. Without `at`, the song's own notes: `text` is added as a new line, or with `replace: true` is all of them. One undo step. Answers the note as it is now.",
                object(
                    json!({
                        "text": { "type": "string", "description": "The note." },
                        "at": place_schema(),
                        "id": { "type": "integer", "description": "An anchored note's id, to change or remove it." },
                        "done": { "type": "boolean", "description": "An anchored note ticked off (or open again)." },
                        "remove": { "type": "boolean" },
                        "replace": { "type": "boolean", "description": "For the song's own notes: `text` is all of them." },
                        "song": song,
                    }),
                    &[],
                ),
            ),
        ];
        Notes { inner, ops }
    }

    fn op(&self, name: &str) -> Result<&Op, Fault> {
        self.ops
            .iter()
            .find(|op| op.name == name)
            .ok_or_else(|| Fault::new(Class::NotFound, format!("there's no operation {name}")))
    }

    /// The title of the song this connection points at, when the app tells
    /// it: `studio.use_song` with none gives back the song before, which is
    /// then put back.
    fn pointed_at(&self) -> Option<String> {
        let before = self.inner.call("studio.use_song", json!({ "song": null })).ok()?;
        let title = before
            .as_str()
            .or_else(|| before["before"].as_str())
            .or_else(|| before["song"].as_str())
            .map(str::to_owned);
        if let Some(title) = &title {
            let _ = self.inner.call("studio.use_song", json!({ "song": title }));
        }
        title
    }

    /// The library's song `wanted` (by title, case apart), whole as the
    /// library holds it.
    fn library_song(&self, wanted: Option<&str>) -> Result<Option<Value>, Fault> {
        let title = match wanted.map(str::to_owned).or_else(|| self.pointed_at()) {
            Some(title) => title,
            None => return Ok(None),
        };
        let library = self.inner.call("read.get_library", json!({}))?;
        // `{"songs": {"<id>": {"folder", "song": {…}}}}`: the song files, by id.
        let songs: Vec<Value> = match &library["songs"] {
            Value::Object(by_id) => by_id.values().map(|entry| entry["song"].clone()).collect(),
            Value::Array(list) => list.clone(),
            _ => Vec::new(),
        };
        let wanted = title.trim().to_lowercase();
        Ok(songs.into_iter().find(|song| {
            song["title"].as_str().is_some_and(|each| {
                each.trim().to_lowercase() == wanted || song["id"].as_str().is_some_and(|id| id.to_lowercase() == wanted)
            })
        }))
    }

    fn anchored(&self) -> Result<(project::ProjectState, Vec<Value>), Fault> {
        let (project, _) = song_place::project_with_sections(&*self.inner)?;
        let notes = project
            .points_of_interest
            .points()
            .iter()
            .map(|point| json!({ "id": point.id.0, "text": point.note, "done": point.done, "at": song_place::described(&project, point.at) }))
            .collect();
        Ok((project, notes))
    }

    fn read(&self, args: &Value) -> Result<Value, Fault> {
        let song = match self.library_song(args["song"].as_str()) {
            Ok(Some(song)) => json!({ "title": song["title"], "id": song["id"], "text": song["notes"].as_str().unwrap_or_default() }),
            Ok(None) => Value::Null,
            Err(why) => json!({ "unavailable": why.message }),
        };
        let (_, anchored) = self.anchored()?;
        Ok(json!({ "song": song, "anchored": anchored }))
    }

    fn write(&self, args: &Value) -> Result<Value, Fault> {
        let opened = self.inner.begin_group("Song notes").is_ok();
        let done = self.write_one(args);
        if opened {
            self.inner.end_group("Song notes", done.is_ok())?;
        }
        done
    }

    fn write_one(&self, args: &Value) -> Result<Value, Fault> {
        let text = args["text"].as_str();
        if args["at"].is_object() || args["id"].is_u64() {
            return self.write_anchored(args, text);
        }
        let Some(text) = text else {
            return Err(Fault::bad_arguments(
                "song_notes.write",
                "`text` is the note (and `at` where it is anchored, none for the song's own)",
            ));
        };
        let Some(mut song) = self.library_song(args["song"].as_str())? else {
            return Err(Fault::new(
                Class::NotFound,
                "the song isn't in the library, or this connection points at none: name it with `song` (its title)",
            )
            .with_see(["read.get_library"])
            .with_retry(Retry::AfterReading));
        };
        let was = song["notes"].as_str().unwrap_or_default().to_owned();
        let now = if args["replace"] == true || was.trim().is_empty() {
            text.to_owned()
        } else {
            format!("{}\n{text}", was.trim_end())
        };
        song["notes"] = json!(now);
        self.inner.call("library.put_song", json!({ "song": song }))?;
        Ok(json!({ "song": song["title"], "text": now, "was": was }))
    }

    fn write_anchored(&self, args: &Value, text: Option<&str>) -> Result<Value, Fault> {
        let (project, _) = self.anchored()?;
        let at = |project: &project::ProjectState| -> Result<f64, Fault> { song_place::start_of(project, &args["at"], "song_notes.write") };
        if let Some(id) = args["id"].as_u64() {
            let point = project
                .points_of_interest
                .points()
                .iter()
                .find(|point| point.id.0 == id)
                .ok_or_else(|| {
                    Fault::new(Class::NotFound, format!("there's no anchored note {id}"))
                        .with_see(["song_notes.read"])
                        .with_retry(Retry::AfterReading)
                })?;
            if args["remove"] == true {
                self.inner
                    .call("points_of_interest.remove_points_of_interest", json!({ "ids": [id] }))?;
                return Ok(json!({ "id": id, "removed": true, "was": point.note }));
            }
            if let Some(text) = text {
                self.inner
                    .call("points_of_interest.set_point_of_interest_note", json!({ "id": id, "note": text }))?;
            }
            if args["at"].is_object() {
                self.inner.call(
                    "points_of_interest.move_point_of_interest",
                    json!({ "id": id, "at": at(&project)? }),
                )?;
            }
            if let Some(done) = args["done"].as_bool() {
                self.inner
                    .call("points_of_interest.set_point_of_interest_done", json!({ "id": id, "done": done }))?;
            }
            let (_, notes) = self.anchored()?;
            return Ok(notes.into_iter().find(|note| note["id"] == json!(id)).unwrap_or(Value::Null));
        }
        let text = text.ok_or_else(|| Fault::bad_arguments("song_notes.write", "`text` is the note"))?;
        let id = project
            .points_of_interest
            .points()
            .iter()
            .map(|point| point.id.0)
            .max()
            .unwrap_or(0)
            + 1;
        let point = PointOfInterest {
            id: MarkId(id),
            at: at(&project)?,
            note: text.to_owned(),
            done: args["done"] == true,
        };
        self.inner
            .call("points_of_interest.add_point_of_interest", json!({ "point": point }))?;
        let (_, notes) = self.anchored()?;
        Ok(notes.into_iter().find(|note| note["id"] == json!(id)).unwrap_or(Value::Null))
    }
}

impl Surface for Notes {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        let name = self.op(op)?.name.clone();
        let args = if args.is_null() { json!({}) } else { args };
        match name.as_str() {
            "song_notes.read" => self.read(&args),
            "song_notes.write" => self.write(&args),
            other => Err(Fault::new(Class::NotFound, format!("there's no operation {other}"))),
        }
    }
}
