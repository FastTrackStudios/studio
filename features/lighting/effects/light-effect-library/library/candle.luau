-- the key light wavering slowly and slightly like a candle, never quite still — ballads and the quietest intros
return {
	family = "intensity",
	about = "the key light wavering slowly and slightly like a candle, never quite still — ballads and the quietest intros",
	kind = "continuous",
	weight = "light",
	tags = { "flicker", "key", "ballad", "ambient" },
	recipe = {
		steps = {
			{
				apply = {
					{
						Random = {
							absolute = false,
							attack = 0.6,
							attr = "Dimmer",
							decay = 0.4,
							high = 0.06,
							level_var = 0.02,
							low = -0.08,
							seed = 6007,
							speed_var = 0.4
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
							attack = 0.6,
							attr = "Dimmer",
							decay = 0.4,
							high = 0.06,
							level_var = 0.02,
							low = -0.08,
							seed = 6007,
							speed_var = 0.4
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
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
