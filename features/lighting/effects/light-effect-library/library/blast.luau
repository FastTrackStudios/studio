-- every role at full white and falling away over two beats — the biggest hit, for the top of the energy fader and the ending
return {
	family = "one-shot",
	about = "every role at full white and falling away over two beats — the biggest hit, for the top of the energy fader and the ending",
	kind = "hit",
	weight = "heavy",
	tags = { "blast", "white", "all", "final" },
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", 1 }, { { ColorAdd = { channel = "Red" } }, 1 }, { { ColorAdd = { channel = "Green" } }, 1 }, { { ColorAdd = { channel = "Blue" } }, 1 }, { { ColorAdd = { channel = "White" } }, 1 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 }, { { ColorAdd = { channel = "Red" } }, 0 }, { { ColorAdd = { channel = "Green" } }, 0 }, { { ColorAdd = { channel = "Blue" } }, 0 }, { { ColorAdd = { channel = "White" } }, 0 } } } }, ease = { Curve = { accel = 1, decel = -1 } }, transition = 1, width = 4 },
		},
		target = { Union = { { Role = "Key" }, { Role = "Wash" }, { Role = "Back" }, { Role = "Bars" }, { Role = "Movers" }, { Role = "Beams" }, { Role = "Floor" }, { Role = "Audience" } } },
		timing = {
			direction = "Forward",
			measure = 2,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		},
	},
}
