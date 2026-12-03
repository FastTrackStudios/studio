#!/usr/bin/env python3
"""Write fanfare.musicxml: eight bars written for the Studio tree (ours, no
one else's), bridging Unbreakable and the Ode to Joy, there to change meter:

  1   4/4  brass and timpani, f: D
  2-3 3/4  the strings join: D, then G
  4   2/4  A7
  5-7 6/8  woodwind arpeggios in eighths, mf, a crescendo: D, G, A
  8   4/4  A major held, ff, a fermata: the dominant of the Ode's D

Quarter = 120, D major. Run it from this folder: `python3 fanfare.py`.
"""

DIV = 6
LETTERS = "CDEFGAB"
NATURAL = [0, 2, 4, 5, 7, 9, 11]
TYPES = {24: ("whole", 0), 18: ("half", 1), 12: ("half", 0), 9: ("quarter", 1), 6: ("quarter", 0), 3: ("eighth", 0)}
METERS = [(4, 4), (3, 4), (3, 4), (2, 4), (6, 8), (6, 8), (6, 8), (4, 4)]
LENGTH = [b * 4 * DIV // t for b, t in METERS]


def parse(name):
    letter = LETTERS.index(name[0])
    rest, alter = name[1:], 0
    while rest and rest[0] in "#b":
        alter += 1 if rest[0] == "#" else -1
        rest = rest[1:]
    return letter, alter, int(rest)


def move(name, diatonic, chromatic):
    letter, alter, octave = parse(name)
    target = 12 * (octave + 1) + NATURAL[letter] + alter + chromatic
    index = letter + diatonic
    new_letter, new_octave = index % 7, octave + index // 7
    new_alter = target - (12 * (new_octave + 1) + NATURAL[new_letter])
    return LETTERS[new_letter] + ("#" * new_alter if new_alter > 0 else "b" * -new_alter) + str(new_octave)


class Part:
    def __init__(self, pid, name, clef="G", transpose=None, unpitched=None):
        self.pid, self.name, self.clef, self.transpose, self.unpitched = pid, name, clef, transpose, unpitched
        self.bars = [None] * 8
        self.say = [[] for _ in range(8)]

    def play(self, bar, events):
        """events: (pitches or None, duration, extras)."""
        self.bars[bar] = events


def note(part, pitch, duration, extras, chord):
    out = ["<note>", "<chord/>" if chord else ""]
    if pitch is None:
        out.append("<rest/>")
    elif part.unpitched:
        step, octave, instrument = part.unpitched[pitch]
        out.append(f"<unpitched><display-step>{step}</display-step><display-octave>{octave}</display-octave></unpitched>")
    else:
        written = move(pitch, -part.transpose[0], -part.transpose[1]) if part.transpose else pitch
        letter, alter, octave = parse(written)
        out.append(f"<pitch><step>{LETTERS[letter]}</step>{f'<alter>{alter}</alter>' if alter else ''}<octave>{octave}</octave></pitch>")
    out.append(f"<duration>{duration}</duration>")
    if part.unpitched and pitch is not None:
        out.append(f'<instrument id="{part.pid}-{part.unpitched[pitch][2]}"/>')
    shape = TYPES[duration]
    out.append(f"<voice>1</voice><type>{shape[0]}</type>" + "<dot/>" * shape[1])
    marks = []
    if extras.get("art") and not chord:
        marks.append("<articulations>" + "".join(f"<{a}/>" for a in extras["art"]) + "</articulations>")
    if extras.get("roll") and not chord:
        marks.append('<ornaments><tremolo type="single">3</tremolo></ornaments>')
    if extras.get("slur") and not chord:
        marks.append(f'<slur type="{extras["slur"]}" number="1"/>')
    if extras.get("fermata") and not chord:
        marks.append("<fermata/>")
    if marks:
        out.append("<notations>" + "".join(marks) + "</notations>")
    out.append("</note>")
    return "".join(out)


def direction(xml):
    return f'<direction placement="below"><direction-type>{xml}</direction-type></direction>'


def measure(part, bar):
    out = [f'<measure number="{bar + 1}">']
    attrs = []
    if bar == 0:
        attrs.append(f"<divisions>{DIV}</divisions>")
        fifths = 0 if part.unpitched else {None: 2, (-1, -2): 4, (-4, -7): 3}[part.transpose]
        attrs.append(f"<key><fifths>{fifths}</fifths><mode>major</mode></key>")
    if bar == 0 or METERS[bar] != METERS[bar - 1]:
        attrs.append(f"<time><beats>{METERS[bar][0]}</beats><beat-type>{METERS[bar][1]}</beat-type></time>")
    if bar == 0:
        clef = {"G": ("G", 2), "F": ("F", 4), "C": ("C", 3), "P": ("percussion", 2)}[part.clef]
        attrs.append(f"<clef><sign>{clef[0]}</sign><line>{clef[1]}</line></clef>")
        if part.transpose:
            attrs.append(f"<transpose><diatonic>{part.transpose[0]}</diatonic><chromatic>{part.transpose[1]}</chromatic></transpose>")
    if attrs:
        out.append("<attributes>" + "".join(attrs) + "</attributes>")
    if bar == 0 and part.pid == "P1":
        out.append('<direction placement="above"><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>120</per-minute></metronome></direction-type><sound tempo="120"/></direction>')
    out.extend(part.say[bar])
    events = part.bars[bar] or [(None, LENGTH[bar], {})]
    for pitches, duration, extras in events:
        for k, pitch in enumerate(pitches or [None]):
            out.append(note(part, pitch, duration, extras, chord=k > 0))
    out.append("</measure>")
    return "".join(out)


PARTS = [
    Part("P1", "Flute"), Part("P2", "Oboe"), Part("P3", "Clarinet in Bb", transpose=(-1, -2)), Part("P4", "Bassoon", clef="F"),
    Part("P5", "Horns in F", transpose=(-4, -7)), Part("P6", "Trumpet in Bb", transpose=(-1, -2)), Part("P7", "Trombone", clef="F"),
    Part("P8", "Bass Trombone", clef="F"), Part("P9", "Tuba", clef="F"), Part("P10", "Timpani", clef="F"),
    Part("P11", "Percussion", clef="P", unpitched={"BD": ("F", 4, "I36"), "CR": ("A", 5, "I50")}),
    Part("P12", "Violin 1"), Part("P13", "Violin 2"), Part("P14", "Viola", clef="C"), Part("P15", "Violoncello", clef="F"), Part("P16", "Contrabass", clef="F"),
]
FL, OB, CL, BN, HN, TP, TB, BTB, TU, TIM, PERC, VN1, VN2, VA, VC, CB = PARTS
Q, H, W, E, DQ, DH = 6, 12, 24, 3, 9, 18
ACC = {"art": ["accent"]}

# Bar 1, 4/4: the call.
TP.play(0, [(["D5"], Q, ACC), (["D5"], E, {}), (["D5"], E, {}), (["A5"], H, {"art": ["strong-accent"]})])
HN.play(0, [(["F#4", "A4"], H, {}), (["E4", "A4"], H, {})])
TB.play(0, [(["D3", "A3"], W, {})])
BTB.play(0, [(["D2"], W, {})])
TU.play(0, [(["D2"], W, {})])
TIM.play(0, [(["A2"], W, {"roll": True})])
PERC.play(0, [(["CR", "BD"], Q, {}), (None, Q, {}), (None, H, {})])
# Bars 2-3, 3/4: the strings join, D then G.
for bar, (low, chord) in ((1, ("D2", ["D4", "F#4", "A4"])), (2, ("G2", ["D4", "G4", "B4"]))):
    TP.play(bar, [([move(chord[2], 7, 12)], Q, ACC), ([move(chord[1], 7, 12)], Q, {}), ([move(chord[0], 7, 12)], Q, {})])
    HN.play(bar, [(chord[1:], DH, {})])
    TB.play(bar, [([move(p, -7, -12) for p in chord[1:]], DH, {})])
    BTB.play(bar, [([low], DH, {})])
    TU.play(bar, [([low], DH, {})])
    VN1.play(bar, [([move(chord[2], 7, 12)], DH, {"roll": True})])
    VN2.play(bar, [([move(chord[1], 7, 12)], DH, {"roll": True})])
    VA.play(bar, [([chord[0]], DH, {"roll": True})])
    VC.play(bar, [([move(low, 7, 12)], DH, {})])
    CB.play(bar, [([move(low, 7, 12)], DH, {})])
    TIM.play(bar, [(["D3" if low == "D2" else "A2"], Q, {}), (None, H, {})])
# Bar 4, 2/4: A7.
TP.play(3, [(["A5"], Q, ACC), (["G5"], Q, {})])
HN.play(3, [(["C#5", "E4"], H, {})])
TB.play(3, [(["E3", "G3"], H, {})])
for part in (BTB, TU):
    part.play(3, [(["A1"], H, {})])
for part, pitch in ((VN1, "G5"), (VN2, "E5"), (VA, "C#4"), (VC, "A2"), (CB, "A2")):
    part.play(3, [([pitch], H, {})])
TIM.play(3, [(["A2"], Q, {}), (["A2"], Q, {})])
# Bars 5-7, 6/8: woodwind arpeggios, the strings holding.
ARPS = {4: ["D5", "F#5", "A5", "D6", "A5", "F#5"], 5: ["G5", "B5", "D6", "G6", "D6", "B5"], 6: ["A5", "C#6", "E6", "A6", "E6", "C#6"]}
ROOTS = {4: "D", 5: "G", 6: "A"}
for bar, arp in ARPS.items():
    slur = lambda i: {"slur": "start"} if i == 0 else {"slur": "stop"} if i == 5 else {}
    FL.play(bar, [([p], E, slur(i)) for i, p in enumerate(arp)])
    OB.play(bar, [([move(p, -7, -12)], E, slur(i)) for i, p in enumerate(arp)])
    CL.play(bar, [([move(p, -7, -12)], E, slur(i)) for i, p in enumerate(arp)])
    root = ROOTS[bar]
    BN.play(bar, [([root + "3"], DQ, {}), ([root + "3"], DQ, {})])
    VN1.play(bar, [([arp[3]], DH, {})])
    VN2.play(bar, [([arp[1]], DH, {})])
    VA.play(bar, [([move(arp[0], -7, -12)], DH, {})])
    VC.play(bar, [([root + "3"], DQ, {"art": ["staccato"]}), ([root + "2"], DQ, {"art": ["staccato"]})])
    CB.play(bar, [([root + "2"], DQ, {"art": ["staccato"]}), (None, DQ, {})])
    HN.play(bar, [([move(arp[0], -7, -12)], DH, {})])
# Bar 8, 4/4: A major, held.
HOLD = {"fermata": True}
for part, notes in ((FL, ["A5", "E6"]), (OB, ["C#5", "A5"]), (CL, ["E4"]), (BN, ["A2", "A3"]), (HN, ["A4", "C#5"]), (TP, ["E5"]), (TB, ["C#3", "E3"]),
                    (BTB, ["A1"]), (TU, ["A1"]), (VN1, ["A5", "C#6"]), (VN2, ["E5"]), (VA, ["A3", "C#4"]), (VC, ["A2", "E3"]), (CB, ["A2"])):
    part.play(7, [(notes, W, dict(HOLD))])
TIM.play(7, [(["A2"], W, {"roll": True, "fermata": True})])
PERC.play(7, [(["CR", "BD"], W, dict(HOLD))])
# Dynamics.
for part in (TP, HN, TB, BTB, TU, TIM, PERC):
    part.say[0].append(direction("<dynamics><f/></dynamics>"))
for part in (VN1, VN2, VA, VC, CB):
    part.say[1].append(direction("<dynamics><f/></dynamics>"))
for part in (FL, OB, CL, BN):
    part.say[4].append(direction("<dynamics><mf/></dynamics>"))
for part in PARTS:
    part.say[5].append(direction('<wedge type="crescendo"/>'))
    part.say[7].append(direction("<dynamics><ff/></dynamics>"))


def score():
    out = ['<?xml version="1.0" encoding="UTF-8"?>', '<score-partwise version="4.0">', "<work><work-title>Fanfare</work-title></work>",
           '<identification><creator type="composer">Studio golden session</creator><rights>Written for the Studio tree.</rights></identification>', "<part-list>"]
    for part in PARTS:
        out.append(f'<score-part id="{part.pid}"><part-name>{part.name}</part-name>')
        if part.unpitched:
            for _, (_, _, i) in part.unpitched.items():
                out.append(f'<score-instrument id="{part.pid}-{i}"><instrument-name>{i}</instrument-name></score-instrument>')
            for _, (_, _, i) in part.unpitched.items():
                out.append(f'<midi-instrument id="{part.pid}-{i}"><midi-channel>10</midi-channel><midi-unpitched>{i[1:]}</midi-unpitched></midi-instrument>')
        out.append("</score-part>")
    out.append("</part-list>")
    for part in PARTS:
        out.append(f'<part id="{part.pid}">' + "".join(measure(part, bar) for bar in range(8)) + "</part>")
    out.append("</score-partwise>")
    return "\n".join(out) + "\n"


with open("fanfare.musicxml", "w", encoding="utf-8") as f:
    f.write(score())
