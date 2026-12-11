-- the wash snapping up and falling straight back — every charted hit, snares and stabs
return {
	family = "one-shot",
	about = "the wash snapping up and falling straight back — every charted hit, snares and stabs",
	kind = "hit",
	weight = "medium",
	tags = { "bump", "wash" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0.595 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 3
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 0.45,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
