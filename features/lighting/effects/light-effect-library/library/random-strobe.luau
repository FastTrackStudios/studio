-- single lights flashing in a scattered order, chaos rather than a machine — drops and last choruses
return {
	family = "intensity",
	about = "single lights flashing in a scattered order, chaos rather than a machine — drops and last choruses",
	kind = "fill",
	weight = "heavy",
	tags = { "strobe", "chaos" },
	recipe = {
		steps = {
			{
				apply = {
					{
						Random = {
							absolute = true,
							attack = 0,
							attr = "Dimmer",
							decay = 0,
							high = 1,
							level_var = 0,
							low = 0,
							seed = 4409,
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
							absolute = true,
							attack = 0,
							attr = "Dimmer",
							decay = 0,
							high = 1,
							level_var = 0,
							low = 0,
							seed = 4409,
							speed_var = 0.5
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
			measure = 1,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		},
		tricks = { { Shuffle = 4409 } }
	},
}
