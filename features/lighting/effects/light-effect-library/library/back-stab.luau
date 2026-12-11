-- the back and bars snapping up and straight back, the front untouched — a hit that keeps a silhouette a silhouette
return {
	family = "one-shot",
	about = "the back and bars snapping up and straight back, the front untouched — a hit that keeps a silhouette a silhouette",
	kind = "hit",
	weight = "medium",
	tags = { "stab", "back-stab", "back", "silhouette-safe" },
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", 0.8 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = { Curve = { accel = 1, decel = -1 } }, transition = 1, width = 2 },
		},
		target = { Union = { { Role = "Back" }, { Role = "Bars" } } },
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
