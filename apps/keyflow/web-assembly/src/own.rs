//! What a person made with nobody signed in is in this browser and nowhere
//! else: whether the browser will keep it, said as it answers, and all of it
//! as files to take away.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::future::Future;
use std::io::{Cursor, Write as _};
use std::pin::Pin;
use std::rc::Rc;

use dioxus::prelude::{ReadableExt as _, WritableExt as _};
use drive_access::device::Device;
use keyflow_pages::handout::{HandOut, Handed, file_name};
use keyflow_pages::state::Keyflow;
use keyflow_pages::supply::{Banner, Offer};

use crate::here::{Here, joined};
use crate::sets::Sets;

/// How well this browser keeps what's made in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// It agreed not to clear it.
    Lasts,
    /// It's there, and the browser may clear it: it refused, or hasn't said.
    ForNow,
    /// It took nothing.
    Nothing,
}

impl How {
    /// What Home says of it. `signed_in`: it's what was made before that.
    #[must_use]
    pub fn said(self, signed_in: bool) -> &'static str {
        match self {
            How::Lasts if signed_in => "The charts you made before signing in are kept in this browser only.",
            How::ForNow if signed_in => {
                "The charts you made before signing in are only in this browser, which may clear them. Save a copy."
            }
            How::Nothing if signed_in => {
                "This browser keeps nothing of the charts made before signing in. Save a copy before you close this page."
            }
            How::Lasts => "What you made here is kept in this browser only. Sign in, and you can move it to your account.",
            How::ForNow => "What you made here is only in this browser, which may clear it. Save a copy.",
            How::Nothing => "This browser keeps nothing of what you make. Save a copy before you sign in or close this page.",
        }
    }
}

/// Asks the browser whether it keeps what's here for good.
pub type Lasting = Rc<dyn Fn() -> Pin<Box<dyn Future<Output = bool>>>>;

/// The setlists as the page has them, once they're read.
pub type OpenSets = Rc<RefCell<Option<Rc<dyn Sets>>>>;

/// A person's work in this browser.
#[derive(Clone)]
pub struct Own {
    lasting: Lasting,
    signed_in: bool,
    copy: Rc<dyn Fn() -> Pin<Box<dyn Future<Output = Vec<(String, Vec<u8>)>>>>>,
}

impl PartialEq for Own {
    fn eq(&self, other: &Own) -> bool {
        Rc::ptr_eq(&self.copy, &other.copy)
    }
}

impl Own {
    /// The charts `here`, the setlists on `sets` (`open`: the page's own) and
    /// the marks on `marks`.
    pub fn new<S: Device + Clone + 'static>(here: Here<S>, sets: S, open: OpenSets, marks: S, lasting: Lasting, signed_in: bool) -> Own {
        let copy = move || -> Pin<Box<dyn Future<Output = Vec<(String, Vec<u8>)>>>> {
            let (here, sets, open, marks) = (here.clone(), sets.clone(), open.clone(), marks.clone());
            Box::pin(async move {
                let open = open.borrow().as_ref().and_then(|sets| sets.waiting());
                files(&here, &sets, open, &marks).await
            })
        };
        Own {
            lasting,
            signed_in,
            copy: Rc::new(copy),
        }
    }

    /// How what's in the browser is kept, as it says now.
    pub async fn how(&self) -> How {
        if (self.lasting)().await { How::Lasts } else { How::ForNow }
    }

    /// [`Own::tell`], once the browser has answered.
    pub fn say(&self, keyflow: Keyflow, was: &str) {
        let (own, was) = (self.clone(), was.to_owned());
        dioxus::core::spawn_forever(async move {
            let how = own.how().await;
            own.tell(keyflow, &was, how);
        });
    }

    /// All of it, saved as one file by `out`: why it wasn't, if so.
    pub async fn save(&self, out: &dyn HandOut, name: &str) -> Option<String> {
        let files = (self.copy)().await;
        if files.is_empty() {
            return Some("There is nothing of yours here yet".to_owned());
        }
        let zip = match zipped(&files) {
            Ok(zip) => zip,
            Err(why) => return Some(format!("Not saved: {why}")),
        };
        match out.save(name, "application/zip", &zip, "").await {
            Handed::Not(why) => Some(why),
            Handed::Over | Handed::Done(_) => None,
        }
    }

    /// Home says `how` it's kept, and offers the copy. `was`: what it said before, that still stands.
    pub fn tell(&self, keyflow: Keyflow, was: &str, how: How) {
        let mut supply = keyflow.supply;
        let text = [was, how.said(self.signed_in)].join(" ").trim().to_owned();
        let said = supply
            .peek()
            .as_ref()
            .and_then(|supply| supply.banner.as_ref().map(|banner| banner.text.clone()));
        if said.as_ref() == Some(&text) {
            return;
        }
        supply.with_mut(|supply| {
            let Some(supply) = supply else { return };
            let offer = supply.banner.take().and_then(|banner| banner.offer);
            supply.banner = Some(Banner { text, offer });
            if supply.also.iter().all(|also| also.label != SAVE) {
                supply.also.push(self.offer(keyflow));
            }
        });
    }

    fn offer(&self, keyflow: Keyflow) -> Offer {
        let own = self.clone();
        Offer {
            label: SAVE.to_owned(),
            press: Rc::new(move || {
                let own = own.clone();
                dioxus::core::spawn_forever(async move {
                    if let Some(why) = own.save(&crate::paper::Browser, &copy_name()).await {
                        let mut said = keyflow.said;
                        said.set(Some(why));
                    }
                });
            }),
        }
    }
}

const SAVE: &str = "Save a copy";

/// What the copy is called: the day it was made.
#[must_use]
pub fn copy_name() -> String {
    let day = crate::sets::today();
    format!("Keyflow {:04}-{:02}-{:02}.zip", day.year, day.month, day.day)
}

/// Each file of a person's work and its place: their charts and marks, and
/// their setlists as Studio's folder has them, each chart in one a project.
async fn files<S: Device + Clone + 'static>(
    here: &Here<S>,
    sets: &S,
    open: Option<setlist_drive::Waiting>,
    marks: &S,
) -> Vec<(String, Vec<u8>)> {
    let charts = here.all().await;
    let mut taken = BTreeSet::new();
    let mut files = Vec::new();
    for chart in joined(crate::made_up(), charts.clone()) {
        let made = charts.iter().any(|own| own.from == chart.from);
        let marked = crate::marks::here(marks, "", &chart.from)
            .await
            .and_then(|marks| serde_json::to_vec_pretty(&marks).ok());
        if !made && marked.is_none() {
            continue;
        }
        let title = free(&chart.title, &mut taken);
        if made {
            files.push((format!("Charts/{}", file_name(&title, "kf")), chart.text.clone().into_bytes()));
        }
        if let Some(marked) = marked {
            files.push((format!("Charts/{}", file_name(&title, "marks.json")), marked));
        }
    }
    for (from, bytes) in here.unread().await {
        let title = free(from.trim_end_matches(".kf"), &mut taken);
        files.push((format!("Unread/{}", file_name(&title, "json")), bytes));
    }
    files.extend(crate::sets::copied(sets.clone(), open, &joined(crate::made_up(), charts)).await);
    files
}

/// `title`, numbered when a file has it (whatever the case: a disk may not tell).
fn free(title: &str, taken: &mut BTreeSet<String>) -> String {
    let numbered = (2..).map(|n| format!("{title} {n}"));
    let free = std::iter::once(title.to_owned())
        .chain(numbered)
        .find(|title| !taken.contains(&file_name(title, "kf").to_lowercase()));
    let title = free.unwrap_or_default();
    taken.insert(file_name(&title, "kf").to_lowercase());
    title
}

fn zipped(files: &[(String, Vec<u8>)]) -> zip::result::ZipResult<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let plain = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, bytes) in files {
        zip.start_file(path.as_str(), plain)?;
        zip.write_all(bytes)?;
    }
    Ok(zip.finish()?.into_inner())
}
