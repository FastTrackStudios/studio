export const apps = ["session", "signal", "ignition"] as const;
export type App = (typeof apps)[number];
export type Page = "studio" | App;
/** The words of a query or a fragment the apps' web shell reads (apps/studio-web, `opening`). */
export const words = [
  "place", "setlist", "tab", "song", "realtime", "share", "org", "fixture", "follow", "device", "mode",
];
export const repository = "https://github.com/FastTrackStudios/studio";
export const domain = "https://fasttrackstudio.app";
export const home = (id: Page) =>
  id === "studio" ? domain : `https://${id}.fasttrackstudio.app`;

interface Product {
  name: string;
  color: string;
  category: string;
  headline: [string, string];
  intro: string;
  screen: string;
  alt: string;
  phone: string;
  /** On the app's own page: the app as it looks today (web/site/apps, tests/web/landing-shots.mjs). */
  own?: { screen: string; alt: string; phone: string };
  features: [string, string, string][];
}

export const products: Record<App, Product> = {
  session: {
    name: "Session",
    color: "#62b8ff",
    category: "Multitrack editing, mixing & live playback",
    headline: ["Mix the song.", "Play the set."],
    intro:
      "Edit multitracks and mix your song in the studio. On stage, play backing tracks while the band follows the chart and lyrics.",
    screen: "arrangement",
    alt: "Color-coded multitrack arrangement in Session",
    phone: "session-phone-overview",
    features: [
      [
        "Edit the arrangement",
        "Line up takes, mark song sections, and draw volume changes on the timeline. Ride the guitar up for the solo and back down under the vocal.",
        "automation",
      ],
      [
        "Build the set",
        "Put songs in show order and pull up the next one from the setlist. The band can follow the same running order on a phone.",
        "session-desktop-overview",
      ],
      [
        "Mix the tracks",
        "Solo the harmony parts to check their timing, then bring them back under the lead vocal. For a live set, mute the parts the band covers.",
        "session-desktop-mixer",
      ],
      [
        "Follow the chart",
        "See the chords and lyrics together. When rehearsal jumps back to the verse, the chart follows playback.",
        "chart-with-lyrics",
      ],
    ],
  },
  signal: {
    name: "Signal",
    color: "#56e59b",
    category: "Guitar tones & live rigs",
    headline: ["Your rig,", "song by song."],
    intro:
      "Dial in a guitar sound for the mix. Save it as a patch and bring it to the stage, with changes timed to the song in Session.",
    screen: "signal-desktop-switches",
    alt: "Signal performance switches for clean, crunch, drive, and lead patches",
    phone: "signal-phone-signal",
    own: {
      screen: "signal-patch",
      alt: "A clean patch in Signal, with its drive, amp, and time effects",
      phone: "signal-switches-phone",
    },
    features: [
      [
        "Shape your tone",
        "Connect pedals, amps, and effects in a signal chain. Save different sounds for the quiet verse and the big chorus.",
        "signal-browser",
      ],
      [
        "Reach the right control",
        "Map several parameters to a macro so you can adjust a sound mid-song without opening each effect.",
        "signal-macros-phone",
      ],
      [
        "Switch on cue",
        "Change patches by hand or tie them to a bar in Session. Run Signal on its own machine or inside Session.",
        "signal-switches-phone",
      ],
    ],
  },
  ignition: {
    name: "Ignition",
    color: "#ff9d49",
    category: "Lighting design & live control",
    headline: ["Light the stage", "to the song."],
    intro:
      "Design a light show in the studio against a reference track. Preview it on a 3D stage, then run cues live from your phone.",
    screen: "ignition-desktop-looks",
    alt: "Amber and blue beams in the Ignition 3D stage preview",
    phone: "ignition-phone-ignition",
    own: {
      screen: "ignition-busk",
      alt: "Ignition's hit, fill, and build pads beside the 3D stage and the song's timeline",
      phone: "ignition-busk-phone",
    },
    features: [
      [
        "Build a look",
        "Set the color and focus of the lights. Preview the scene on a virtual stage before you get to the venue.",
        "ignition-busk",
      ],
      [
        "Program the changes",
        "Place a lighting change on a song section. When the band repeats that section in Session, the cue follows it.",
        "ignition-song",
      ],
      [
        "Take over live",
        "Use the phone console to hit an accent, build energy, or hold a look when the band extends the ending.",
        "ignition-busk-phone",
      ],
    ],
  },
};
