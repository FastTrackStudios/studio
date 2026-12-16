-- the key, washes, back and bars snapping near full with white in them and falling away over a beat and a half — the everyday hit that reads, short of a blast
return {
	family = "one-shot",
	about = "the key, washes, back and bars snapping near full with white in them and falling away over a beat and a half — the everyday hit that reads, short of a blast",
	kind = "hit",
	weight = "medium",
	tags = { "punch", "bump", "white", "wash", "back" },
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", 0.9 }, { { ColorAdd = { channel = "White" } }, 0.55 }, { { ColorAdd = { channel = "Red" } }, 0.3 }, { { ColorAdd = { channel = "Green" } }, 0.3 }, { { ColorAdd = { channel = "Blue" } }, 0.3 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 }, { { ColorAdd = { channel = "White" } }, 0 }, { { ColorAdd = { channel = "Red" } }, 0 }, { { ColorAdd = { channel = "Green" } }, 0 }, { { ColorAdd = { channel = "Blue" } }, 0 } } } }, ease = { Curve = { accel = 1, decel = -1 } }, transition = 1, width = 3 },
		},
		target = { Union = { { Role = "Key" }, { Role = "Wash" }, { Role = "Back" }, { Role = "Bars" }, { Role = "Floor" } } },
		timing = {
			direction = "Forward",
			measure = 1.5,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		},
	},
}
