export const apps = ["session", "signal", "ignition"] as const;
export type App = (typeof apps)[number];
export type Page = "studio" | App;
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
  features: [string, string, string][];
}

export const products: Record<App, Product> = {
  session: {
    name: "Session",
    color: "#62b8ff",
    category: "Multitrack playback",
    headline: ["Run the set", "from one timeline."],
    intro:
      "Play backing tracks, mix stems, and follow charts and lyrics as the song moves. Session keeps the rig and the lights on the same beat.",
    screen: "arrangement",
    alt: "Color-coded multitrack arrangement in Session",
    phone: "session-phone-overview",
    features: [
      [
        "Build the set",
        "Put songs in show order and pull up the next one from the setlist. The band can follow the same running order on a phone.",
        "session-desktop-overview",
      ],
      [
        "Mix the tracks",
        "Balance backing vocals, keys, and percussion. Solo a stem to check a part or mute it when a player covers it live.",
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
    category: "Live guitar rigs",
    headline: ["Your rig,", "song by song."],
    intro:
      "Build a guitar rig, save your sounds as patches, and switch them live or let Session follow the arrangement for you.",
    screen: "signal-desktop-switches",
    alt: "Signal performance switches for clean, crunch, drive, and lead patches",
    phone: "signal-phone-signal",
    features: [
      [
        "Shape your tone",
        "Connect pedals, amps, and effects in a signal chain. Save different sounds for the quiet verse and the big chorus.",
        "a-pedalboard",
      ],
      [
        "Reach the right control",
        "Map several parameters to a macro so you can adjust a sound mid-song without opening each effect.",
        "signal-desktop-macros",
      ],
      [
        "Switch on cue",
        "Change patches by hand or tie them to a bar in Session. Run Signal on its own machine or inside Session.",
        "signal-desktop-switches",
      ],
    ],
  },
  ignition: {
    name: "Ignition",
    color: "#ff9d49",
    category: "Stage lighting",
    headline: ["Light the stage", "to the song."],
    intro:
      "Program lighting cues against the song timeline, preview the stage in 3D, and take over live from your phone.",
    screen: "ignition-desktop-looks",
    alt: "Amber and blue beams in the Ignition 3D stage preview",
    phone: "ignition-phone-ignition",
    features: [
      [
        "Build a look",
        "Set the color and focus of the lights. Preview the scene on a virtual stage before you get to the venue.",
        "ignition-desktop-looks",
      ],
      [
        "Program the changes",
        "Place a lighting change on a song section. When the band repeats that section in Session, the cue follows it.",
        "ignition-desktop-fx",
      ],
      [
        "Take over live",
        "Use the phone console to hit an accent, build energy, or hold a look when the band extends the ending.",
        "ignition-phone-ignition",
      ],
    ],
  },
};
