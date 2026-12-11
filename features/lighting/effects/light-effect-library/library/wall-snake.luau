-- a head crawling a serpentine path across the wash with a fading tail — the matrix move, for a bridge or a breakdown that needs one thing happening
return {
	family = "matrix",
	about = "a head crawling a serpentine path across the wash with a fading tail — the matrix move, for a bridge or a breakdown that needs one thing happening",
	kind = "continuous",
	weight = "medium",
	tags = { "matrix", "snake" },
	recipe = {
		apply = {
			Canvas = {
				channel = {
					attr = "Dimmer",
					canvas = "wash",
					high = 0,
					low = -0.85,
					quantity = "Brightness",
					relative = true
				},
				recipe = {
					plane = "Wall",
					source = {
						Snake = { color = { 1, 1, 1 }, direction = "Horizontal", rows = 4, tail = 0.35 }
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
