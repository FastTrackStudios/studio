//! The chart out of a browser: its pages put in the page for the print
//! dialog (which saves a PDF too), and a file handed to the browser to save.

use dioxus::prelude::*;
use keyflow_pages::handout::{HandOut, Handed, Handing};

/// The browser's print dialog and its downloads.
pub struct Browser;

/// The pages, shown only on paper (whatever paper the printer has: a page is
/// fitted to it), where nothing else of the page is. They
/// stay until the page is next used (a phone prints after `print()` is
/// back), and the page has the chart's name meanwhile: the PDF's.
const PRINT: &str = r#"
    const [title, pages] = await dioxus.recv();
    document.getElementById("keyflow-paper")?.remove();
    const paper = document.createElement("div");
    paper.id = "keyflow-paper";
    paper.innerHTML = `<style>
        @media screen { #keyflow-paper { display: none } }
        @media print {
            @page { size: portrait; margin: 0 }
            html, body { position: static !important; height: auto !important; margin: 0 !important; overflow: visible !important; background: #fff !important }
            body > *:not(#keyflow-paper) { display: none !important }
            #keyflow-paper svg { display: block; width: 100%; height: auto; margin: 0 auto; max-height: 100vh; break-inside: avoid; break-after: page }
            #keyflow-paper svg:last-of-type { break-after: auto }
        }
    </style>` + pages.join("");
    // A page is as wide as fits, its own shape: nothing beside it is printed.
    for (const page of paper.querySelectorAll("svg")) {
        const { width, height } = page.viewBox.baseVal;
        if (height > 0) page.style.width = `min(100%, calc(100vh * ${width / height}))`;
    }
    document.body.append(paper);
    const had = document.title;
    document.title = title;
    const used = () => {
        removeEventListener("pointerdown", used, true);
        removeEventListener("keydown", used, true);
        paper.remove();
        if (document.title === title) document.title = had;
    };
    addEventListener("afterprint", () => {
        addEventListener("pointerdown", used, true);
        addEventListener("keydown", used, true);
    }, { once: true });
    setTimeout(() => window.print(), 0);
"#;

const SAVE: &str = r#"
    const [name, type, body] = await dioxus.recv();
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([typeof body === "string" ? body : new Uint8Array(body)], { type }));
    link.download = name;
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(link.href), 60000);
"#;

impl HandOut for Browser {
    fn print(&self, title: &str, pages: Vec<String>, _beside: &str) -> Handing {
        // At once, in the press that asked: a browser won't later.
        handed(document::eval(PRINT).send((title, pages)), "Not printed")
    }

    fn save(&self, name: &str, kind: &str, bytes: &[u8], _beside: &str) -> Handing {
        // Text goes over as text, the rest as its numbers.
        let sent = match std::str::from_utf8(bytes) {
            Ok(text) => document::eval(SAVE).send((name, kind, text)),
            Err(_) => document::eval(SAVE).send((name, kind, bytes)),
        };
        handed(sent, "Not saved")
    }
}

/// How it went: the browser has it, or it never reached it (`not`).
fn handed<E: std::fmt::Display>(sent: Result<(), E>, not: &str) -> Handing {
    let how = match sent {
        Ok(()) => Handed::Over,
        Err(why) => {
            tracing::warn!(%why, "the chart didn't reach the browser");
            Handed::Not(format!("{not}: {why}"))
        }
    };
    Box::pin(std::future::ready(how))
}
