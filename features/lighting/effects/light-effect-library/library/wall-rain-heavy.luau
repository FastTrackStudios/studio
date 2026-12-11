-- the same rain twice as fast with more columns and a shorter tail — a downpour, for a drop or a breakdown's last bar
return {
	family = "matrix",
	about = "the same rain twice as fast with more columns and a shorter tail — a downpour, for a drop or a breakdown's last bar",
	kind = "fill",
	weight = "heavy",
	tags = { "matrix", "rain" },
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
					source = { Rain = { color = { 1, 1, 1 }, columns = 8, seed = 991, tail = 0.22 } },
					timing = {
						direction = "Forward",
						measure = 8,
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
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
