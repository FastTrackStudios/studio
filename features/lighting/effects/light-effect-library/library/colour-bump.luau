-- the wash flushing hot for a moment and settling back to its colour — hits in a section that is already bright
return {
	family = "one-shot",
	about = "the wash flushing hot for a moment and settling back to its colour — hits in a section that is already bright",
	kind = "hit",
	weight = "medium",
	tags = { "colour-bump", "colour", "wash" },
	recipe = {
		steps = {
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, 0.8 },
							{ { ColorAdd = { channel = "Amber" } }, 0.6 },
							{ { ColorAdd = { channel = "Green" } }, -0.4 },
							{ { ColorAdd = { channel = "Blue" } }, -0.6 }
						}
					}
				},
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, 0 },
							{ { ColorAdd = { channel = "Amber" } }, 0 },
							{ { ColorAdd = { channel = "Green" } }, 0 },
							{ { ColorAdd = { channel = "Blue" } }, 0 }
						}
					}
				},
				ease = { Curve = { accel = 1, decel = -1 } },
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
