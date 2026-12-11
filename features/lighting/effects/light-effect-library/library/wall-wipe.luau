-- one soft bar crossing the wash bottom to top — the simplest thing a wall can do that a row cannot
return {
	family = "matrix",
	about = "one soft bar crossing the wash bottom to top — the simplest thing a wall can do that a row cannot",
	kind = "continuous",
	weight = "light",
	tags = { "matrix", "wipe" },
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
					source = { Wipe = { color = { 1, 1, 1 }, direction = "Vertical", width = 0.45 } },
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
