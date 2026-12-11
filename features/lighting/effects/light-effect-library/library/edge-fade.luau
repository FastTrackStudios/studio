-- the wash dimming toward both edges and evening out again over four bars, the centre held — ballads, a light on the middle
return {
	family = "intensity",
	about = "the wash dimming toward both edges and evening out again over four bars, the centre held — ballads, a light on the middle",
	kind = "continuous",
	weight = "light",
	tags = { "breathe", "ballad" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Fan = {
							attr = "Dimmer",
							fan = { curve = "Sine", from = -0.7, shape = "CentreOut", to = 0 },
							relative = true
						}
					}
				},
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Wash" },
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
