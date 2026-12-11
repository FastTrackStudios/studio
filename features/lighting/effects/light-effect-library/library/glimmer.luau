-- a few scattered lamps on the back glinting up a little and away over a beat — the lowest hit there is, for a hanging look at low energy
return {
	family = "one-shot",
	about = "a few scattered lamps on the back glinting up a little and away over a beat — the lowest hit there is, for a hanging look at low energy",
	kind = "hit",
	weight = "light",
	tags = { "glimmer", "back", "scatter" },
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", 0.25 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = { Curve = { accel = 1, decel = -1 } }, transition = 1, width = 2 },
		},
		target = { Union = { { Role = "Back" }, { Role = "Bars" } } },
		timing = {
			direction = "Forward",
			measure = 1,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Shuffle = 2903 } },
	},
}
