-- Heart Isn't Ready: "Those deep blues and almost dipping into purples" (the artist):
-- the lamps crossfading from deep blue to purple and back over four bars, in
-- blocks out of step. A step-table recipe (colour palettes by name), riding in
-- the look.
return {
	family = "colour",
	about = "deep blue dipping into purple and back over four bars, in blocks out of step — from Heart Isn't Ready",
	kind = "continuous",
	weight = "light",
	tags = { "colour", "drift" },
	song = "Heart Isn't Ready",
	recipe = {
		steps = {
			{ apply = { { Color = "Deep Blue" } }, ease = "Sine", transition = 1, width = 2 },
			{ apply = { { Color = "Purple" } }, ease = "Sine", transition = 1, width = 1 },
		},
		target = { Role = "Wash" },
		timing = { direction = "Forward", measure = 16, once = false, phase_offset_deg = 0, phase_spread_deg = 270, speed = { Master = "Song" } },
		tricks = { { Group = 6 } },
	},
}
