-- the blinders alternating odds and evens at eighths, white — drops, a few bars at most
return {
	family = "intensity",
	about = "the blinders alternating odds and evens at eighths, white — drops, a few bars at most",
	kind = "fill",
	weight = "heavy",
	tags = { "blinder", "audience", "strobe", "chase" },
	recipe = {
		steps = {
			{
				apply = {
					{
						Delta = {
							{ "Dimmer", 0.9 },
							{ { ColorAdd = { channel = "Red" } }, 0.9 },
							{ { ColorAdd = { channel = "Green" } }, 0.9 },
							{ { ColorAdd = { channel = "Blue" } }, 0.9 },
							{ { ColorAdd = { channel = "White" } }, 0.9 }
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
						Delta = {
							{ "Dimmer", 0 },
							{ { ColorAdd = { channel = "Red" } }, 0 },
							{ { ColorAdd = { channel = "Green" } }, 0 },
							{ { ColorAdd = { channel = "Blue" } }, 0 },
							{ { ColorAdd = { channel = "White" } }, 0 }
						}
					}
				},
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Audience" },
		timing = {
			direction = "Forward",
			measure = 1,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 180,
			speed = { Master = "Song" }
		},
		tricks = { { Group = 2 } }
	},
}
