-- Hey!: the beams drifting side to side and a little up and down over eight
-- bars, the pairs against each other: subtle movement for the verses.
-- A step-table recipe.
return {
	family = "movement",
	about = "the beams drifting a metre and a half side to side over eight bars, pairs against each other — subtle verse movement",
	kind = "move",
	weight = "light",
	tags = { "beams", "sway" },
	song = "Hey!",
	recipe = {
		steps = {
			{ apply = { { FocusDelta = { x = 0.0, y = 0.0, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = 1.5, y = 0.4, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = 0.0, y = 0.0, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = -1.5, y = -0.4, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
		},
		target = { Role = "Movers" },
		timing = { direction = "Forward", measure = 32, once = false, phase_offset_deg = 0, phase_spread_deg = 180, speed = { Master = "Song" } },
	},
}
