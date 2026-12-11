-- the wash flashing hard on and off at eighths — peaks only, a few bars at a time
return {
	family = "intensity",
	about = "the wash flashing hard on and off at eighths — peaks only, a few bars at a time",
	kind = "fill",
	weight = "heavy",
	tags = { "strobe" },
	recipe = {
		steps = {
			{ apply = { { Dimmer = 1 } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Dimmer = 0 } }, ease = "Linear", transition = 0, width = 1 }
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 1,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
