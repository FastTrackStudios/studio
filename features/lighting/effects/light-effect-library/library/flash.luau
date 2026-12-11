-- the wash, back and bars flashing white and falling away over a beat — the everyday big hit, short of a blast
return {
	family = "one-shot",
	about = "the wash, back and bars flashing white and falling away over a beat — the everyday big hit, short of a blast",
	kind = "hit",
	weight = "heavy",
	tags = { "flash", "white" },
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", 0.8 }, { { ColorAdd = { channel = "Red" } }, 0.8 }, { { ColorAdd = { channel = "Green" } }, 0.8 }, { { ColorAdd = { channel = "Blue" } }, 0.8 }, { { ColorAdd = { channel = "White" } }, 0.8 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 }, { { ColorAdd = { channel = "Red" } }, 0 }, { { ColorAdd = { channel = "Green" } }, 0 }, { { ColorAdd = { channel = "Blue" } }, 0 }, { { ColorAdd = { channel = "White" } }, 0 } } } }, ease = { Curve = { accel = 1, decel = -1 } }, transition = 1, width = 3 },
		},
		target = { Union = { { Role = "Wash" }, { Role = "Back" }, { Role = "Bars" } } },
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
