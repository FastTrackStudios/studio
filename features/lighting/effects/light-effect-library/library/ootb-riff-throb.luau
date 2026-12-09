-- Out Of The Black (JT's Senior Recital): every half note a hard hit and a fast fall to a fifth — the riff's pulse on whatever it rides
-- A step-table recipe: plays on any Studio with the effect library. The
-- lane it is placed on chooses the fixtures.
return {
	family = "intensity",
	about = "every half note a hard hit and a fast fall to a fifth — the riff's pulse on whatever it rides",
	kind = "continuous",
	weight = "medium",
	tags = { "riff", "throb", "half-notes" },
	song = "Out Of The Black",
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", -0.8 } } } }, ease = { Curve = { accel = 1, decel = -1 } }, transition = 1, width = 3 }
		},
		target = { Role = "Wash" },
		timing = { direction = "Forward", measure = 2, once = false, phase_offset_deg = 0, phase_spread_deg = 0, speed = { Master = "Song" } },
	},
}
