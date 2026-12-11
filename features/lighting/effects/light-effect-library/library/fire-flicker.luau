-- the wash guttering like firelight, every fixture at its own rate — under an amber look in intros and bridges
return {
	family = "intensity",
	about = "the wash guttering like firelight, every fixture at its own rate — under an amber look in intros and bridges",
	kind = "continuous",
	weight = "light",
	tags = { "flicker", "fire", "warm" },
	recipe = {
		steps = {
			{
				apply = {
					{
						Random = {
							absolute = false,
							attack = 0.3,
							attr = "Dimmer",
							decay = 0.2,
							high = 0.2,
							level_var = 0.1,
							low = -0.2,
							seed = 5563,
							speed_var = 0.6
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
							attack = 0.3,
							attr = "Dimmer",
							decay = 0.2,
							high = 0.2,
							level_var = 0.1,
							low = -0.2,
							seed = 5563,
							speed_var = 0.6
						}
					}
				},
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Wash" },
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
