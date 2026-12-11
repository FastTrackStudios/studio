-- the key light flickering unevenly like a television on a face, every fixture at its own rate — intros and spoken sections
return {
	family = "intensity",
	about = "the key light flickering unevenly like a television on a face, every fixture at its own rate — intros and spoken sections",
	kind = "continuous",
	weight = "light",
	tags = { "flicker", "key", "radio" },
	recipe = {
		steps = {
			{
				apply = {
					{
						Random = {
							absolute = false,
							attack = 0,
							attr = "Dimmer",
							decay = 0,
							high = 0.15,
							level_var = 0.05,
							low = -0.4,
							seed = 4117,
							speed_var = 0.5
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
						Random = {
							absolute = false,
							attack = 0,
							attr = "Dimmer",
							decay = 0,
							high = 0.15,
							level_var = 0.05,
							low = -0.4,
							seed = 4117,
							speed_var = 0.5
						}
					}
				},
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Key" },
		timing = {
			direction = "Forward",
			measure = 2,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
