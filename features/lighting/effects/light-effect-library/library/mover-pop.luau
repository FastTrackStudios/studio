-- the beams popping bright and falling back over half a beat — a hit carried by the movers alone, for a stage that should stay put
return {
	family = "one-shot",
	about = "the beams popping bright and falling back over half a beat — a hit carried by the movers alone, for a stage that should stay put",
	kind = "hit",
	weight = "medium",
	tags = { "mover-pop", "beams", "silhouette-safe" },
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", 0.7 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = { Curve = { accel = 1, decel = -1 } }, transition = 1, width = 2 },
		},
		target = { Union = { { Role = "Beams" }, { Role = "Movers" } } },
		timing = {
			direction = "Forward",
			measure = 0.5,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		},
	},
}
