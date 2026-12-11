-- drops falling down each column on its own offset — weather rather than a chase, and the one effect that reads as *down* on a tower wall
return {
	family = "matrix",
	about = "drops falling down each column on its own offset — weather rather than a chase, and the one effect that reads as *down* on a tower wall",
	kind = "continuous",
	weight = "medium",
	tags = { "matrix", "rain" },
	recipe = {
		apply = {
			Canvas = {
				channel = {
					attr = "Dimmer",
					canvas = "wash",
					high = 0,
					low = -0.8,
					quantity = "Brightness",
					relative = true
				},
				recipe = {
					plane = "Wall",
					source = { Rain = { color = { 1, 1, 1 }, columns = 4, seed = 5081, tail = 0.45 } },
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
