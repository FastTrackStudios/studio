-- scattered white flashes on the back wall with long dark gaps, each strike falling away — intros and breakdowns
return {
	family = "intensity",
	about = "scattered white flashes on the back wall with long dark gaps, each strike falling away — intros and breakdowns",
	kind = "continuous",
	weight = "medium",
	tags = { "lightning", "back", "storm" },
	recipe = {
		steps = {
			{
				apply = {
					{
						Random = {
							absolute = false,
							attack = 0,
							attr = "Dimmer",
							decay = 0.3,
							high = 1,
							level_var = 0,
							low = -0.05,
							seed = 7331,
							speed_var = 0.7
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
							decay = 0.3,
							high = 1,
							level_var = 0,
							low = -0.05,
							seed = 7331,
							speed_var = 0.7
						}
					}
				},
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Back" },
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
