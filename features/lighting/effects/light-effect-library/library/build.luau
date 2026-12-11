-- the wash filling one light at a time over two bars, then resetting — pre-choruses and risers
return {
	family = "intensity",
	about = "the wash filling one light at a time over two bars, then resetting — pre-choruses and risers",
	kind = "build",
	weight = "medium",
	tags = { "riser", "fill-up" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", -0.7 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Build",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
