-- the back, bars and floor blooming up in a quarter beat and dying over three — a chord or a swell, never a stab
return {
	family = "one-shot",
	about = "the back, bars and floor blooming up in a quarter beat and dying over three — a chord or a swell, never a stab",
	kind = "hit",
	weight = "light",
	tags = { "bloom", "swell", "chord", "back" },
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = "Linear", transition = 0, width = 0.01 },
			{ apply = { { Delta = { { "Dimmer", 0.5 } } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = { Curve = { accel = 1, decel = -1 } }, transition = 1, width = 3 },
		},
		target = { Union = { { Role = "Back" }, { Role = "Bars" }, { Role = "Floor" } } },
		timing = {
			direction = "Forward",
			measure = 1,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		},
	},
}
