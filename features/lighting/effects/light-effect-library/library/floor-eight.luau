-- every beam tracing a three metre figure of eight on the floor over four bars — bridges, the eight in the room
return {
	family = "movement",
	about = "every beam tracing a three metre figure of eight on the floor over four bars — bridges, the eight in the room",
	kind = "move",
	weight = "light",
	tags = { "beams", "figure-eight", "floor" },
	recipe = {
		steps = {
			{
				apply = { { FocusDelta = { x = 0, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 0.57402515, y = 0.53033006, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 1.0606601, y = 0.75, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 1.3858192, y = 0.53033006, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 1.5, y = -0.00000006556708, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 1.3858192, y = -0.5303302, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 1.0606601, y = -0.75, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 0.5740249, y = -0.5303299, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -0.00000013113416, y = 0.00000013113416, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -0.57402515, y = 0.53033006, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -1.0606604, y = 0.75, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -1.3858196, y = 0.5303297, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -1.5, y = -0.00000001788732, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -1.3858192, y = -0.53033024, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -1.0606598, y = -0.75, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -0.57402515, y = -0.53033006, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Movers" },
		timing = {
			direction = "Forward",
			measure = 16,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
