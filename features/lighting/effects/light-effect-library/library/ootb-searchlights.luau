-- Out Of The Black (JT's Senior Recital): the beams sweeping six metres side to side across the room over four bars, half against the other half — searchlights for a riff or a bridge
-- A step-table recipe: plays on any Studio with the effect library. The
-- lane it is placed on chooses the fixtures.
return {
	family = "movement",
	about = "the beams sweeping six metres side to side across the room over four bars, half against the other half — searchlights for a riff or a bridge",
	kind = "move",
	weight = "light",
	tags = { "beams", "searchlight" },
	song = "Out Of The Black",
	recipe = {
		steps = {
			{ apply = { { FocusDelta = { x = 0.0000, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = 1.1481, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = 2.1213, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = 2.7716, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = 3.0000, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = 2.7716, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = 2.1213, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = 1.1481, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = 0.0000, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = -1.1481, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = -2.1213, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = -2.7716, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = -3.0000, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = -2.7716, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = -2.1213, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { FocusDelta = { x = -1.1481, y = 0.0000, z = 0 } } }, ease = "Sine", transition = 1, width = 1 }
		},
		target = { Role = "Movers" },
		timing = { direction = "Forward", measure = 16, once = false, phase_offset_deg = 0, phase_spread_deg = 180, speed = { Master = "Song" } },
	},
}
