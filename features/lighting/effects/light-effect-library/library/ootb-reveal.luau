-- Out Of The Black (JT's Senior Recital): a white slam that decays into the look over three beats — the first hit out of the black
-- A step-table recipe: plays on any Studio with the effect library. The
-- lane it is placed on chooses the fixtures.
return {
	family = "one-shot",
	about = "a white slam that decays into the look over three beats — the first hit out of the black",
	kind = "hit",
	weight = "heavy",
	tags = { "blast", "white", "reveal" },
	song = "Out Of The Black",
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", 1 }, { { ColorAdd = { channel = "Red" } }, 1 }, { { ColorAdd = { channel = "Green" } }, 1 }, { { ColorAdd = { channel = "Blue" } }, 1 }, { { ColorAdd = { channel = "White" } }, 1 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 }, { { ColorAdd = { channel = "Red" } }, 0 }, { { ColorAdd = { channel = "Green" } }, 0 }, { { ColorAdd = { channel = "Blue" } }, 0 }, { { ColorAdd = { channel = "White" } }, 0 } } } }, ease = { Curve = { accel = 1, decel = -1 } }, transition = 1, width = 6 }
		},
		target = { Role = "Wash" },
		timing = { direction = "Forward", measure = 4, once = true, phase_offset_deg = 0, phase_spread_deg = 0, speed = { Master = "Song" } },
	},
}
