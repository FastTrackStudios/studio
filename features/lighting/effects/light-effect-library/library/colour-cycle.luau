-- the whole wash drifting round the spectrum together over four bars — outros and ambient verses, over white or a pale look
return {
	family = "colour",
	about = "the whole wash drifting round the spectrum together over four bars — outros and ambient verses, over white or a pale look",
	kind = "continuous",
	weight = "light",
	tags = { "colour", "drift", "ambient" },
	recipe = {
		steps = {
			{
				apply = {
					{
						Delta = {
							{ { ColorAdd = { channel = "Red" } }, 0 },
							{ { ColorAdd = { channel = "Green" } }, 0.51961523 },
							{ { ColorAdd = { channel = "Blue" } }, -0.5196153 }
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
							{ { ColorAdd = { channel = "Red" } }, 0.22961009 },
							{ { ColorAdd = { channel = "Green" } }, 0.36525688 },
							{ { ColorAdd = { channel = "Blue" } }, -0.59486693 }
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
							{ { ColorAdd = { channel = "Red" } }, 0.42426407 },
							{ { ColorAdd = { channel = "Green" } }, 0.15529136 },
							{ { ColorAdd = { channel = "Blue" } }, -0.5795555 }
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
							{ { ColorAdd = { channel = "Red" } }, 0.5543277 },
							{ { ColorAdd = { channel = "Green" } }, -0.07831576 },
							{ { ColorAdd = { channel = "Blue" } }, -0.47601196 }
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
							{ { ColorAdd = { channel = "Red" } }, 0.6 },
							{ { ColorAdd = { channel = "Green" } }, -0.30000013 },
							{ { ColorAdd = { channel = "Blue" } }, -0.29999986 }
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
							{ { ColorAdd = { channel = "Red" } }, 0.5543277 },
							{ { ColorAdd = { channel = "Green" } }, -0.47601214 },
							{ { ColorAdd = { channel = "Blue" } }, -0.07831574 }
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
							{ { ColorAdd = { channel = "Red" } }, 0.42426407 },
							{ { ColorAdd = { channel = "Green" } }, -0.5795556 },
							{ { ColorAdd = { channel = "Blue" } }, 0.1552915 }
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
							{ { ColorAdd = { channel = "Red" } }, 0.22960998 },
							{ { ColorAdd = { channel = "Green" } }, -0.59486693 },
							{ { ColorAdd = { channel = "Blue" } }, 0.36525702 }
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
							{ { ColorAdd = { channel = "Red" } }, -0.000000052453668 },
							{ { ColorAdd = { channel = "Green" } }, -0.5196153 },
							{ { ColorAdd = { channel = "Blue" } }, 0.5196154 }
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
							{ { ColorAdd = { channel = "Red" } }, -0.22961007 },
							{ { ColorAdd = { channel = "Green" } }, -0.36525685 },
							{ { ColorAdd = { channel = "Blue" } }, 0.59486693 }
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
							{ { ColorAdd = { channel = "Red" } }, -0.42426416 },
							{ { ColorAdd = { channel = "Green" } }, -0.1552913 },
							{ { ColorAdd = { channel = "Blue" } }, 0.5795554 }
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
							{ { ColorAdd = { channel = "Red" } }, -0.55432785 },
							{ { ColorAdd = { channel = "Green" } }, 0.07831594 },
							{ { ColorAdd = { channel = "Blue" } }, 0.47601205 }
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
							{ { ColorAdd = { channel = "Red" } }, -0.6 },
							{ { ColorAdd = { channel = "Green" } }, 0.30000004 },
							{ { ColorAdd = { channel = "Blue" } }, 0.29999995 }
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
							{ { ColorAdd = { channel = "Red" } }, -0.55432767 },
							{ { ColorAdd = { channel = "Green" } }, 0.4760121 },
							{ { ColorAdd = { channel = "Blue" } }, 0.07831554 }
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
							{ { ColorAdd = { channel = "Red" } }, -0.42426392 },
							{ { ColorAdd = { channel = "Green" } }, 0.5795556 },
							{ { ColorAdd = { channel = "Blue" } }, -0.1552917 }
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
							{ { ColorAdd = { channel = "Red" } }, -0.22961007 },
							{ { ColorAdd = { channel = "Green" } }, 0.59486693 },
							{ { ColorAdd = { channel = "Blue" } }, -0.36525714 }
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
