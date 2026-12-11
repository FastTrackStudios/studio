-- two white flashes, a third, and a dim afterglow fading over a bar — a single strike on a break or a crash
return {
	family = "one-shot",
	about = "two white flashes, a third, and a dim afterglow fading over a bar — a single strike on a break or a crash",
	kind = "hit",
	weight = "heavy",
	tags = { "flash", "lightning", "strike", "white" },
	recipe = {
		steps = {
			{
				apply = {
					{
						Delta = {
							{ "Dimmer", 1 },
							{ { ColorAdd = { channel = "Red" } }, 1 },
							{ { ColorAdd = { channel = "Green" } }, 1 },
							{ { ColorAdd = { channel = "Blue" } }, 1 },
							{ { ColorAdd = { channel = "White" } }, 1 }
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
			},
			{
				apply = {
					{
						Delta = {
							{ "Dimmer", 1 },
							{ { ColorAdd = { channel = "Red" } }, 1 },
							{ { ColorAdd = { channel = "Green" } }, 1 },
							{ { ColorAdd = { channel = "Blue" } }, 1 },
							{ { ColorAdd = { channel = "White" } }, 1 }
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
				width = 2
			},
			{
				apply = {
					{
						Delta = {
							{ "Dimmer", 0.8 },
							{ { ColorAdd = { channel = "Red" } }, 0.8 },
							{ { ColorAdd = { channel = "Green" } }, 0.8 },
							{ { ColorAdd = { channel = "Blue" } }, 0.8 },
							{ { ColorAdd = { channel = "White" } }, 0.8 }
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
							{ "Dimmer", 0.25 },
							{ { ColorAdd = { channel = "Red" } }, 0.25 },
							{ { ColorAdd = { channel = "Green" } }, 0.25 },
							{ { ColorAdd = { channel = "Blue" } }, 0.25 },
							{ { ColorAdd = { channel = "White" } }, 0.25 }
						}
					}
				},
				ease = "Linear",
				transition = 0,
				width = 2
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
				ease = { Curve = { accel = 1, decel = -1 } },
				transition = 1,
				width = 8
			}
		},
		target = { Union = { { Role = "Back" }, { Role = "Bars" }, { Role = "Wash" } } },
		timing = {
			direction = "Forward",
			measure = 4,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
