-- a scatter of lamps flicking white across the back and wash and gone within a beat — a light hit that reads as texture, not a bump
return {
	family = "one-shot",
	about = "a scatter of lamps flicking white across the back and wash and gone within a beat — a light hit that reads as texture, not a bump",
	kind = "hit",
	weight = "light",
	tags = { "sparkle", "glimmer", "white", "scatter" },
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", 0.45 }, { { ColorAdd = { channel = "White" } }, 0.6 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 }, { { ColorAdd = { channel = "White" } }, 0 } } } }, ease = { Curve = { accel = 1, decel = -1 } }, transition = 1, width = 2 },
		},
		target = { Union = { { Role = "Back" }, { Role = "Bars" }, { Role = "Wash" } } },
		timing = {
			direction = "Forward",
			measure = 0.75,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Shuffle = 1187 } },
	},
}
