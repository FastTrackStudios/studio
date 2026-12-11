-- a short-tailed snake at a bar a lap — a last-chorus move, too busy for a verse
return {
	family = "matrix",
	about = "a short-tailed snake at a bar a lap — a last-chorus move, too busy for a verse",
	kind = "continuous",
	weight = "heavy",
	tags = { "matrix", "snake" },
	recipe = {
		apply = {
			Canvas = {
				channel = {
					attr = "Dimmer",
					canvas = "wash",
					high = 0,
					low = -0.9,
					quantity = "Brightness",
					relative = true
				},
				recipe = {
					plane = "Wall",
					source = {
						Snake = { color = { 1, 1, 1 }, direction = "Horizontal", rows = 6, tail = 0.18 }
					},
					timing = {
						direction = "Forward",
						measure = 4,
						once = false,
						phase_offset_deg = 0,
						phase_spread_deg = 0,
						speed = { Master = "Song" }
					}
				}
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
