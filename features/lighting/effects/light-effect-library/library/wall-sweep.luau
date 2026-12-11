-- every beam sweeping a three metre line across its aim and back every two bars — choruses, a wall of beams that stays a wall
return {
	family = "movement",
	about = "every beam sweeping a three metre line across its aim and back every two bars — choruses, a wall of beams that stays a wall",
	kind = "move",
	weight = "medium",
	tags = { "beams", "sweep" },
	recipe = {
		steps = {
			{
				apply = { { FocusDelta = { x = 0, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 0.57402515, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 1.0606601, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 1.3858192, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 1.5, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 1.3858192, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 1.0606601, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = 0.5740249, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -0.00000013113416, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -0.57402515, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -1.0606604, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -1.3858196, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -1.5, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -1.3858192, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -1.0606598, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { FocusDelta = { x = -0.57402515, y = 0, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Movers" },
		timing = {
			direction = "Forward",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
