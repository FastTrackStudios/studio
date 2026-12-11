-- cells lighting at random across the wall and fading — a texture, not a move; safe under a verse
return {
	family = "matrix",
	about = "cells lighting at random across the wall and fading — a texture, not a move; safe under a verse",
	kind = "continuous",
	weight = "light",
	tags = { "matrix", "sparkle", "glimmer" },
	recipe = {
		apply = {
			Canvas = {
				channel = {
					attr = "Dimmer",
					canvas = "wash",
					high = 0,
					low = -0.6,
					quantity = "Brightness",
					relative = true
				},
				recipe = {
					plane = "Wall",
					source = { Sparkle = { color = { 1, 1, 1 }, density = 0.28, seed = 3313 } },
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
