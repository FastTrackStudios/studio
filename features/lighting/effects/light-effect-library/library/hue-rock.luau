-- the look leaning warmer then cooler around its own colour over four bars — verses, felt not seen
return {
	family = "colour",
	about = "the look leaning warmer then cooler around its own colour over four bars — verses, felt not seen",
	kind = "continuous",
	weight = "light",
	tags = { "colour", "drift", "verse" },
	recipe = {
		steps = {
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, 0 },
							{ { ColorAdd = { channel = "Blue" } }, -0 }
						}
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, 0.25 },
							{ { ColorAdd = { channel = "Blue" } }, -0.25 }
						}
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, 0.43301272 },
							{ { ColorAdd = { channel = "Blue" } }, -0.43301272 }
						}
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, 0.5 },
							{ { ColorAdd = { channel = "Blue" } }, -0.5 }
						}
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, 0.4330127 },
							{ { ColorAdd = { channel = "Blue" } }, -0.4330127 }
						}
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, 0.24999991 },
							{ { ColorAdd = { channel = "Blue" } }, -0.24999991 }
						}
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, -0.00000004371139 },
							{ { ColorAdd = { channel = "Blue" } }, 0.00000004371139 }
						}
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, -0.2500001 },
							{ { ColorAdd = { channel = "Blue" } }, 0.2500001 }
						}
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, -0.43301272 },
							{ { ColorAdd = { channel = "Blue" } }, 0.43301272 }
						}
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, -0.5 },
							{ { ColorAdd = { channel = "Blue" } }, 0.5 }
						}
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, -0.4330126 },
							{ { ColorAdd = { channel = "Blue" } }, 0.4330126 }
						}
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, -0.24999988 },
							{ { ColorAdd = { channel = "Blue" } }, 0.24999988 }
						}
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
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
