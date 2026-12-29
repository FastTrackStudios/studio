# The equaliser's regions and names

An EQ says what its frequencies are for. On a track called "Kick" it shows a kick's regions behind the curve: Rumble, Weight, Mud, Box, Knock, Click. A region's name is held and moved up or down: that turns the band in it, or makes one there. A band in a region is called as the region is, in its panel and at its point, until it is called something by hand.

## Which instrument

The track's own name decides, then its folders' from the inside out ("In" in "Kick" is a kick). *Regions* at the foot of the EQ chooses another one, which stays with that EQ in the song, or hides the regions.

## Your own

The instruments are files: the ones that come with the EQ are in [`features/dsp/eq/eq-regions/profiles`](../../features/dsp/eq/eq-regions/profiles), and yours go in the folder `EQ Profiles` in Studio's data folder (Linux: `~/.local/share/studio/EQ Profiles`, macOS: `~/Library/Application Support/studio/EQ Profiles`). A file with the name of one that comes with it (`kick.styx`) stands for that one; any other is another instrument in the menu. They are read when the first EQ is opened.

```styx
name "My kick"
tracks (kick "bass drum" bd)
regions (
    {name Weight, low 60, high 145, usual boost}
    {name Mud, low 250, high 300, usual cut}
    {name Click, low 4000, high 8000, usual boost}
)
```

- `tracks`: the words in a track's name that choose it.
- `low` and `high`: from where to where, in Hz (10 to 24000). Two regions may overlap; a band in both is called as the one whose middle is nearer.
- `usual`: `boost`, `cut`, `sweep` (something rings in it: find it, then cut) or `sweet` (by taste). A small sign under the name says it until the region has a band.
- `low_cut` (may be left out): the low cut that takes nothing of the instrument away, in Hz. Kept for later: the EQ doesn't show it yet.
- Up to 12 regions, each called something else.

A file that can't be read is left out, and the log says why.

## For agents

A block keeps its words beside its numbers, in `texts`: `name_3` is what band 3 is called by hand, `profile` the instrument chosen by hand (its file's name). `effects.set_block_text` sets one, or with no text takes it away. `effects_read.get_block` answers an equaliser with its `bands` in words: "Mud -3 dB at 280 Hz". The song's history says a band by its name: "Kick: EQ Mud at 280 Hz, -2 → -3 dB".
