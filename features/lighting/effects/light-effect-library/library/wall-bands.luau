-- three horizontal bands scrolling up the wash — a slow riser under a pre-chorus
return {
	family = "matrix",
	about = "three horizontal bands scrolling up the wash — a slow riser under a pre-chorus",
	kind = "build",
	weight = "light",
	tags = { "matrix", "riser" },
	recipe = {
		apply = {
			Canvas = {
				channel = {
					attr = "Dimmer",
					canvas = "wash",
					high = 0,
					low = -0.7,
					quantity = "Brightness",
					relative = true
				},
				recipe = {
					plane = "Wall",
					source = {
						Band = { color = { 1, 1, 1 }, count = 3, direction = "Vertical", width = 0.4 }
					},
					timing = {
						direction = "Forward",
						measure = 16,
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
			measure = 16,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
