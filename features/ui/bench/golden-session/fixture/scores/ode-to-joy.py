#!/usr/bin/env python3
"""Write ode-to-joy.musicxml: Beethoven's "Ode to Joy" theme (Symphony No. 9,
finale, 1824), orchestrated for the golden session's full orchestra.

The melody is Beethoven's and is in the public domain everywhere (he died in
1827; the symphony was published in 1826). The orchestration is ours, made
for this tree so that every instrument of the orchestra plays: it is not
Beethoven's scoring (his finale has no tuba and a different texture).

24 bars at quarter = 120, 4/4:
  1-8   D major, p: woodwinds and strings, Violin 2 divisi, horns holding,
        the rest of the brass under them pp (held chords, every staff of
        the orchestra written from bar 1).
  9-16  mf, crescendo: Violin 1 takes the tune, Violin 2 and Viola in
        triplet eighths (the tuplets), the brass entering at bar 13.
  17-24 F major (the key change), ff: everyone, tutti, to a held F chord.

Run it from this folder: `python3 ode-to-joy.py` (writes the .musicxml).
"""

import xml.sax.saxutils as su

DIV = 6  # divisions per quarter: eighth 3, triplet eighth 2, dotted quarter 9
Q, H, W, E, DQ, T3 = DIV, 2 * DIV, 4 * DIV, DIV // 2, DIV * 3 // 2, DIV // 3
LETTERS = "CDEFGAB"
# A duration's written shape: (type, dots). A triplet eighth (2) is an eighth.
TYPES = {24: ("whole", 0), 18: ("half", 1), 12: ("half", 0), 9: ("quarter", 1), 6: ("quarter", 0), 3: ("eighth", 0), 2: ("eighth", 0)}
NATURAL = [0, 2, 4, 5, 7, 9, 11]


def parse(name):
    """'F#4' -> (letter index, alter, octave)."""
    letter = LETTERS.index(name[0])
    rest = name[1:]
    alter = 0
    while rest and rest[0] in "#b":
        alter += 1 if rest[0] == "#" else -1
        rest = rest[1:]
    return letter, alter, int(rest)


def midi(note):
    letter, alter, octave = note
    return 12 * (octave + 1) + NATURAL[letter] + alter


def move(name, diatonic, chromatic):
    """`name` moved by `diatonic` letters and `chromatic` semitones."""
    letter, alter, octave = parse(name)
    target = midi((letter, alter, octave)) + chromatic
    index = letter + diatonic
    new_letter, new_octave = index % 7, octave + index // 7
    new_alter = target - midi((new_letter, 0, new_octave))
    return LETTERS[new_letter] + ("#" * new_alter if new_alter > 0 else "b" * -new_alter) + str(new_octave)


# The theme, in D major: (pitch, duration).
A1 = [[("F#4", Q), ("F#4", Q), ("G4", Q), ("A4", Q)], [("A4", Q), ("G4", Q), ("F#4", Q), ("E4", Q)],
      [("D4", Q), ("D4", Q), ("E4", Q), ("F#4", Q)], [("F#4", DQ), ("E4", E), ("E4", H)]]
A2 = A1[:3] + [[("E4", DQ), ("D4", E), ("D4", H)]]
B = [[("E4", Q), ("E4", Q), ("F#4", Q), ("D4", Q)], [("E4", Q), ("F#4", E), ("G4", E), ("F#4", Q), ("D4", Q)],
     [("E4", Q), ("F#4", E), ("G4", E), ("F#4", Q), ("E4", Q)], [("D4", Q), ("E4", Q), ("A3", H)]]
TUNE = A1 + A2 + B + A2  # 16 bars
# Chords, a half bar each: root, third, fifth (D major).
D, A, G = ("D", "F#", "A"), ("A", "C#", "E"), ("G", "B", "D")
HARMONY = [(D, D), (D, A), (D, D), (A, A), (D, D), (D, A), (D, D), (A, D),
           (A, D), (A, D), (A, D), (D, A), (D, D), (D, A), (D, D), (A, D)]


def up(bars, octaves):
    return [[(move(p, 7 * octaves, 12 * octaves), d) for p, d in bar] for bar in bars]


def to_f(name):
    """D major to F major: up a minor third, letter by letter."""
    return move(name, 2, 3)


def chord_note(chord, which, octave):
    return chord[which] + str(octave)


class Part:
    def __init__(self, pid, name, clef="G", transpose=None, unpitched=None):
        self.pid, self.name, self.clef, self.transpose, self.unpitched = pid, name, clef, transpose, unpitched
        self.bars = [[] for _ in range(24)]  # each: list of (kind, args) in time order per voice
        self.directions = [[] for _ in range(24)]  # (offset, xml)

    def voice(self, bar, voice, events):
        """events: (pitches list or None for rest, duration, extras dict)."""
        self.bars[bar].append((voice, events))

    def say(self, bar, xml, offset=0):
        self.directions[bar].append((offset, xml))


def written(name, transpose):
    if not transpose:
        return name
    diatonic, chromatic = transpose
    return move(name, -diatonic, -chromatic)


def note_xml(part, pitch, duration, voice, extras, chord=False):
    out = ["<note>"]
    if chord:
        out.append("<chord/>")
    if pitch is None:
        out.append("<rest/>")
    elif part.unpitched:
        step, octave, instrument = part.unpitched[pitch]
        out.append(f"<unpitched><display-step>{step}</display-step><display-octave>{octave}</display-octave></unpitched>")
    else:
        letter, alter, octave = parse(written(pitch, part.transpose))
        alter_xml = f"<alter>{alter}</alter>" if alter else ""
        out.append(f"<pitch><step>{LETTERS[letter]}</step>{alter_xml}<octave>{octave}</octave></pitch>")
    out.append(f"<duration>{duration}</duration>")
    for tie in extras.get("tie", []):
        out.append(f'<tie type="{tie}"/>')
    shape = TYPES[duration]
    if part.unpitched and pitch is not None:
        out.append(f'<instrument id="{part.pid}-{part.unpitched[pitch][2]}"/>')
    out.append(f"<voice>{voice}</voice>")
    out.append(f"<type>{shape[0]}</type>" + "<dot/>" * shape[1])
    if "tuplet" in extras:
        out.append("<time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>")
    notations = []
    for tie in extras.get("tie", []):
        notations.append(f'<tied type="{tie}"/>')
    if extras.get("slur"):
        notations.append(f'<slur type="{extras["slur"]}" number="1"/>')
    if extras.get("bracket"):
        notations.append(f'<tuplet type="{extras["bracket"]}"/>')
    if extras.get("art"):
        notations.append("<articulations>" + "".join(f"<{a}/>" for a in extras["art"]) + "</articulations>")
    if extras.get("orn"):
        notations.append("<ornaments>" + "".join(extras["orn"]) + "</ornaments>")
    if extras.get("fermata"):
        notations.append("<fermata/>")
    if notations and not chord or (chord and extras.get("art")):
        out.append("<notations>" + "".join(notations) + "</notations>")
    out.append("</note>")
    return "".join(out)


def dynamic(level):
    return f'<direction placement="below"><direction-type><dynamics><{level}/></dynamics></direction-type><sound dynamics="{ {"p": 54, "mf": 89, "f": 106, "ff": 124}.get(level, 80) }"/></direction>'


def words(text):
    return f"<direction><direction-type><words>{su.escape(text)}</words></direction-type></direction>"


def wedge(kind):
    return f'<direction placement="below"><direction-type><wedge type="{kind}"/></direction-type></direction>'


def measure_xml(part, bar, first):
    out = [f'<measure number="{bar + 1}">']
    if first:
        attrs = [f"<divisions>{DIV}</divisions>"]
        fifths = 2
        if part.transpose:
            fifths = {(-1, -2): 4, (-4, -7): 3}[part.transpose]
        attrs.append(f"<key><fifths>{fifths if not part.unpitched else 0}</fifths><mode>major</mode></key>")
        attrs.append("<time><beats>4</beats><beat-type>4</beat-type></time>")
        clef = {"G": ("G", 2), "F": ("F", 4), "C": ("C", 3), "P": ("percussion", 2)}[part.clef]
        attrs.append(f"<clef><sign>{clef[0]}</sign><line>{clef[1]}</line></clef>")
        if part.transpose:
            attrs.append(f"<transpose><diatonic>{part.transpose[0]}</diatonic><chromatic>{part.transpose[1]}</chromatic></transpose>")
        out.append("<attributes>" + "".join(attrs) + "</attributes>")
        if part.pid == "P1":
            out.append('<direction placement="above"><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>120</per-minute></metronome></direction-type><sound tempo="120"/></direction>')
    if bar == 16:
        fifths = -1
        if part.transpose:
            fifths = {(-1, -2): 1, (-4, -7): 0}[part.transpose]
        out.append(f"<attributes><key><fifths>{fifths if not part.unpitched else 0}</fifths><mode>major</mode></key></attributes>")
    for _, xml in sorted(part.directions[bar], key=lambda d: d[0]):
        out.append(xml)
    voices = part.bars[bar] or [(1, [(None, W, {})])]
    for n, (voice, events) in enumerate(voices):
        if n:
            out.append(f"<backup><duration>{W}</duration></backup>")
        for pitches, duration, extras in events:
            if not pitches:
                out.append(note_xml(part, None, duration, voice, extras))
                continue
            for k, pitch in enumerate(pitches):
                out.append(note_xml(part, pitch, duration, voice, extras, chord=k > 0))
    if bar == 23:
        out.append('<barline location="right"><bar-style>light-heavy</bar-style></barline>')
    out.append("</measure>")
    return "".join(out)


# --- the parts, in score order -------------------------------------------
PARTS = [
    Part("P1", "Flute"), Part("P2", "Oboe"), Part("P3", "Clarinet in Bb", transpose=(-1, -2)), Part("P4", "Bassoon", clef="F"),
    Part("P5", "Horns in F", transpose=(-4, -7)), Part("P6", "Trumpet in Bb", transpose=(-1, -2)), Part("P7", "Trombone", clef="F"),
    Part("P8", "Bass Trombone", clef="F"), Part("P9", "Tuba", clef="F"), Part("P10", "Timpani", clef="F"),
    Part("P11", "Percussion", clef="P", unpitched={"BD": ("F", 4, "I36"), "CR": ("A", 5, "I50"), "TRI": ("E", 5, "I82"), "SN": ("C", 5, "I39")}),
    Part("P12", "Violin 1"), Part("P13", "Violin 2"), Part("P14", "Viola", clef="C"), Part("P15", "Violoncello", clef="F"), Part("P16", "Contrabass", clef="F"),
]
FL, OB, CL, BN, HN, TP, TB, BTB, TU, TIM, PERC, VN1, VN2, VA, VC, CB = PARTS


def key_of(bar):
    return (lambda n: n) if bar < 16 else to_f


def tune_bar(bar):
    return TUNE[bar % 16] if bar < 16 else TUNE[bar - 16] if bar < 24 else []


def melody(part, bar, octaves=0, slur=True, art=None):
    notes = [(move(p, 7 * octaves, 12 * octaves), d) for p, d in tune_bar(bar)]
    tr = key_of(bar)
    events = []
    for i, (p, d) in enumerate(notes):
        extras = {}
        if slur and bar % 2 == 0 and i == 0:
            extras["slur"] = "start"
        if slur and bar % 2 == 1 and i == len(notes) - 1:
            extras["slur"] = "stop"
        if art:
            extras["art"] = art
        events.append(([tr(p)], d, extras))
    part.voice(bar, 1, events)


def third_below(name):
    """A diatonic third under `name` in D major."""
    letter, alter, octave = parse(name)
    index = letter - 2
    new_letter, new_octave = index % 7, octave + index // 7
    scale_alter = {0: 1, 3: 1}.get(new_letter, 0)  # C# and F# in D major
    return LETTERS[new_letter] + ("#" if scale_alter else "") + str(new_octave)


def harmony(bar):
    if bar >= 16:
        return HARMONY[bar - 16]
    return HARMONY[bar]


def chord_pitch(bar, half, which, octave):
    return key_of(bar)(chord_note(harmony(bar)[half], which, octave))


def roots(part, bar, octave, pattern, art=None):
    """The bass line: the chord's root on `pattern` ((half, duration) pairs)."""
    events = []
    for half, duration in pattern:
        extras = {"art": art} if art else {}
        events.append(([chord_pitch(bar, half, 0, octave)], duration, extras))
    part.voice(bar, 1, events)


# Section 1: bars 1-8, D major, p.
for bar in range(8):
    melody(FL, bar, octaves=1)
    melody(OB, bar)
    CL.voice(bar, 1, [([third_below(p)], d, {}) for p, d in tune_bar(bar)])
    roots(BN, bar, 3, [(0, Q), (0, Q), (1, Q), (1, Q)], art=["staccato"])
    HN.voice(bar, 1, [([chord_pitch(bar, 0, 2, 4)], H, {}), ([chord_pitch(bar, 1, 2, 4)], H, {})])
    HN.voice(bar, 2, [([chord_pitch(bar, 0, 1, 4)], H, {}), ([chord_pitch(bar, 1, 1, 4)], H, {})])
    VN1.voice(bar, 1, [([chord_pitch(bar, 0, 1, 5)], H, {"art": ["tenuto"]}), ([chord_pitch(bar, 1, 1, 5)], H, {"art": ["tenuto"]})])
    VN2.voice(bar, 1, [([chord_pitch(bar, 0, 2, 4), chord_pitch(bar, 0, 1, 4)], H, {}), ([chord_pitch(bar, 1, 2, 4), chord_pitch(bar, 1, 1, 4)], H, {})])
    VA.voice(bar, 1, [([chord_pitch(bar, half, which, 3 if which else 4)], E, {"art": ["staccato"]}) for half in (0, 1) for which in (0, 1, 2, 1)])
    roots(VC, bar, 2, [(0, H), (1, H)], art=["tenuto"])
    roots(CB, bar, 2, [(0, Q), (0, Q), (1, Q), (1, Q)])
    if bar in (0, 3, 7):
        root = harmony(bar)[0][0]
        TIM.voice(bar, 1, [([root + ("2" if root in "AG" else "3" if root == "D" else "2")], W, {"orn": ['<tremolo type="single">3</tremolo>']})])
    if bar in (0, 4):
        PERC.voice(bar, 1, [(["TRI"], Q, {}), (None, Q, {}), (None, H, {})])
    # The brass under the horns, held: the trumpet on the chord's fifth,
    # the trombones its third and fifth, the bass trombone and tuba its root.
    TP.voice(bar, 1, [([chord_pitch(bar, 0, 2, 4)], H, {"art": ["tenuto"]}), ([chord_pitch(bar, 1, 2, 4)], H, {"art": ["tenuto"]})])
    TB.voice(bar, 1, [([chord_pitch(bar, 0, 1, 3), chord_pitch(bar, 0, 2, 3)], H, {}), ([chord_pitch(bar, 1, 1, 3), chord_pitch(bar, 1, 2, 3)], H, {})])
    roots(BTB, bar, 2, [(0, H), (1, H)])
    TU.voice(bar, 1, [([chord_pitch(bar, 0, 0, 1)], W, {})])
for part in (FL, OB, CL, BN, HN, VN1, VN2, VA, VC, CB, TIM, PERC):
    part.say(0, dynamic("p"))
for part in (TP, TB, BTB, TU):
    part.say(0, dynamic("pp"))
VN2.say(0, words("div."))
CB.say(0, words("pizz."))
# Section 2: bars 9-16, mf, crescendo from 13.
for bar in range(8, 16):
    melody(VN1, bar, octaves=1)
    melody(FL, bar, octaves=1)
    melody(OB, bar, octaves=1 if bar < 12 else 0)
    CL.voice(bar, 1, [([third_below(p)], d, {}) for p, d in tune_bar(bar)])
    roots(BN, bar, 3, [(0, Q), (0, Q), (1, Q), (1, Q)])
    # The triplets: chord tones in eighth triplets, a bracket a beat.
    for part, octave in ((VN2, 4), (VA, 3)):
        events = []
        for beat in range(4):
            half = beat // 2
            tones = [chord_pitch(bar, half, w, octave) for w in (0, 1, 2)]
            for k, tone in enumerate(tones):
                extras = {"tuplet": True}
                if k == 0:
                    extras["bracket"] = "start"
                if k == 2:
                    extras["bracket"] = "stop"
                events.append(([tone], T3, extras))
        part.voice(bar, 1, events)
    roots(VC, bar, 2, [(0, Q), (0, Q), (1, Q), (1, Q)])
    roots(CB, bar, 2, [(0, H), (1, H)])
    TIM.voice(bar, 1, [([harmony(bar)[0][0] + ("2" if harmony(bar)[0][0] == "A" else "3")], Q, {}), (None, Q, {}),
                       ([harmony(bar)[1][0] + ("2" if harmony(bar)[1][0] == "A" else "3")], Q, {}), (None, Q, {})])
    if bar >= 12:
        HN.voice(bar, 1, [([chord_pitch(bar, 0, 2, 4)], H, {}), ([chord_pitch(bar, 1, 2, 4)], H, {})])
        HN.voice(bar, 2, [([chord_pitch(bar, 0, 0, 4)], H, {}), ([chord_pitch(bar, 1, 0, 4)], H, {})])
        melody(TP, bar, slur=False, art=["accent"] if bar == 12 else None)
        TB.voice(bar, 1, [([chord_pitch(bar, 0, 1, 3), chord_pitch(bar, 0, 2, 3)], H, {}), ([chord_pitch(bar, 1, 1, 3), chord_pitch(bar, 1, 2, 3)], H, {})])
        roots(BTB, bar, 2, [(0, H), (1, H)])
        roots(TU, bar, 1, [(0, W)])
        PERC.voice(bar, 1, [(["BD"], Q, {}), (None, Q, {}), (None, H, {})])
for part in (FL, OB, CL, BN, VN1, VN2, VA, VC, CB, TIM):
    part.say(8, dynamic("mf"))
    part.say(12, wedge("crescendo"))
    part.say(15, wedge("stop"), offset=3)
for part in (HN, TP, TB, BTB, TU, PERC):
    part.say(12, dynamic("mf"))
    part.say(12, wedge("crescendo"))
    part.say(15, wedge("stop"), offset=3)
VN2.say(8, words("unis."))
CB.say(8, words("arco"))
# Section 3: bars 17-24, F major, ff, tutti.
for bar in range(16, 24):
    last = bar == 23
    marc = ["strong-accent"] if bar in (16, 20) else None
    melody(TP, bar, slur=False, art=marc)
    melody(VN1, bar, octaves=1)
    melody(FL, bar, octaves=1)
    melody(OB, bar, octaves=1)
    CL.voice(bar, 1, [([to_f(third_below(p))], d, {}) for p, d in tune_bar(bar)])
    HN.voice(bar, 1, [([chord_pitch(bar, 0, 2, 4)], H, {}), ([chord_pitch(bar, 1, 2, 4)], H, {})])
    HN.voice(bar, 2, [([chord_pitch(bar, 0, 1, 4)], H, {}), ([chord_pitch(bar, 1, 1, 4)], H, {})])
    TB.voice(bar, 1, [([chord_pitch(bar, h, 1, 3), chord_pitch(bar, h, 2, 3)], Q, {"art": ["accent"]}) for h in (0, 0, 1, 1)])
    VN2.voice(bar, 1, [([chord_pitch(bar, h, 1, 4), chord_pitch(bar, h, 2, 4)], Q, {"art": ["accent"]}) for h in (0, 0, 1, 1)])
    VA.voice(bar, 1, [([chord_pitch(bar, h, w, 3)], E, {}) for h in (0, 1) for w in (0, 1, 2, 1)])
    for part, octave in ((BN, 2), (VC, 2), (CB, 2), (BTB, 2), (TU, 1)):
        roots(part, bar, octave, [(0, Q), (0, Q), (1, Q), (1, Q)])
    root = harmony(bar)[0][0]
    tim = "F2" if to_f(root + "3")[0] == "F" else "C3"
    TIM.voice(bar, 1, [([tim], Q, {}), ([tim], Q, {}), ([tim], Q, {}), ([tim], Q, {})])
    perc = [(["BD", "CR"] if bar in (16, 20) else ["BD"], Q, {}), (["SN"], Q, {}), (["BD"], Q, {}), (["SN"], Q, {})]
    PERC.voice(bar, 1, perc)
    if last:
        # The last bar: an F chord held, a fermata on every part.
        hold = {"fermata": True}
        for part, notes in ((FL, ["F6", "A5"]), (OB, ["C5", "F5"]), (CL, ["A4"]), (BN, ["F2", "F3"]), (HN, ["F4", "A4"]), (TP, ["F5"]),
                            (TB, ["A3", "C4"]), (BTB, ["F2"]), (TU, ["F1"]), (VN1, ["F5", "A5"]), (VN2, ["C5", "F5"]), (VA, ["A3", "C4"]),
                            (VC, ["F2", "C3"]), (CB, ["F2"])):
            part.bars[bar] = [(1, [(notes, W, dict(hold))])]
        TIM.bars[bar] = [(1, [(["F2"], W, {"orn": ['<tremolo type="single">3</tremolo>'], "fermata": True})])]
        PERC.bars[bar] = [(1, [(["CR", "BD"], Q, {}), (["SN"], 3 * Q, {"orn": ['<tremolo type="single">3</tremolo>'], "fermata": True})])]
for part in PARTS:
    part.say(16, dynamic("ff"))
TP.say(16, words("a2"))


def score():
    out = ['<?xml version="1.0" encoding="UTF-8"?>',
           '<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">',
           '<score-partwise version="4.0">',
           "<work><work-title>Ode to Joy</work-title></work>",
           '<identification><creator type="composer">Ludwig van Beethoven (theme, 1824)</creator><creator type="arranger">Studio golden session</creator>'
           "<rights>Melody in the public domain; this orchestration made for the Studio tree.</rights></identification>",
           "<part-list>"]
    for part in PARTS:
        out.append(f'<score-part id="{part.pid}"><part-name>{su.escape(part.name)}</part-name>')
        if part.unpitched:
            for _, (_, _, instrument) in part.unpitched.items():
                out.append(f'<score-instrument id="{part.pid}-{instrument}"><instrument-name>{instrument}</instrument-name></score-instrument>')
            for _, (_, _, instrument) in part.unpitched.items():
                out.append(f'<midi-instrument id="{part.pid}-{instrument}"><midi-channel>10</midi-channel><midi-unpitched>{instrument[1:]}</midi-unpitched></midi-instrument>')
        out.append("</score-part>")
    out.append("</part-list>")
    for part in PARTS:
        out.append(f'<part id="{part.pid}">')
        for bar in range(24):
            out.append(measure_xml(part, bar, bar == 0))
        out.append("</part>")
    out.append("</score-partwise>")
    return "\n".join(out) + "\n"


with open("ode-to-joy.musicxml", "w", encoding="utf-8") as f:
    f.write(score())
