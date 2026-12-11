-- every beam tracing a box, corner to corner, every two bars — choruses that want a harder shape than a circle
return {
	family = "movement",
	about = "every beam tracing a box, corner to corner, every two bars — choruses that want a harder shape than a circle",
	kind = "move",
	weight = "medium",
	tags = { "beams", "box" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", -16 }, { "Tilt", 16 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 16 }, { "Tilt", 16 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 16 }, { "Tilt", -16 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -16 }, { "Tilt", -16 } } } },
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
