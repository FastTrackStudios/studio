//! The chart out of a browser: its pages put in the page for the print
//! dialog (which saves a PDF too), and a file handed to the browser to save.

use dioxus::prelude::*;
use keyflow_pages::handout::HandOut;

/// The browser's print dialog and its downloads.
pub struct Browser;

/// The pages, shown only on paper, where nothing else of the page is. They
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
            @page { size: A4; margin: 0 }
            html, body { position: static !important; height: auto !important; margin: 0 !important; overflow: visible !important; background: #fff !important }
            body > *:not(#keyflow-paper) { display: none !important }
            #keyflow-paper svg { display: block; width: 100%; height: auto; max-height: 100vh; break-inside: avoid; break-after: page }
            #keyflow-paper svg:last-of-type { break-after: auto }
        }
    </style>` + pages.join("");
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
    const [name, text] = await dioxus.recv();
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([text], { type: "text/plain;charset=utf-8" }));
    link.download = name;
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(link.href), 60000);
"#;

impl HandOut for Browser {
    fn print(&self, title: &str, pages: Vec<String>) {
        if let Err(why) = document::eval(PRINT).send((title, pages)) {
            tracing::warn!(%why, "the pages didn't reach the print dialog");
        }
    }

    fn save(&self, name: &str, text: &str) {
        if let Err(why) = document::eval(SAVE).send((name, text)) {
            tracing::warn!(%why, "the file didn't reach the browser");
        }
    }
}
