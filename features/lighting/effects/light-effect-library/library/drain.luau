-- the wash emptying one light at a time over two bars, then resetting — ends of sections, outros
return {
	family = "intensity",
	about = "the wash emptying one light at a time over two bars, then resetting — ends of sections, outros",
	kind = "continuous",
	weight = "light",
	tags = { "drain", "outro" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.85 } } } },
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
