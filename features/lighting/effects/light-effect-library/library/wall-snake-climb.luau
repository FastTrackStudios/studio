-- the same snake weaving up the columns instead of across the rows — reads as a climb on a rig with height, as a slow chase on one without
return {
	family = "matrix",
	about = "the same snake weaving up the columns instead of across the rows — reads as a climb on a rig with height, as a slow chase on one without",
	kind = "continuous",
	weight = "medium",
	tags = { "matrix", "snake", "climb" },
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
						Snake = { color = { 1, 1, 1 }, direction = "Vertical", rows = 4, tail = 0.35 }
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
