-- a brief white flash through whatever colour the wash is in, once a bar — choruses, the cheapest accent there is
return {
	family = "colour",
	about = "a brief white flash through whatever colour the wash is in, once a bar — choruses, the cheapest accent there is",
	kind = "hit",
	weight = "light",
	tags = { "flash", "white", "colour" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { { ColorAdd = { channel = "White" } }, 0.8 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { { ColorAdd = { channel = "White" } }, 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 15
			}
		},
		target = { Role = "Wash" },
		timing = {
			direction = "Forward",
			measure = 4,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
