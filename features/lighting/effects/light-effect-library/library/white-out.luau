-- the whole stage to full white for a bar, then released — the last hit of the song, once
return {
	family = "one-shot",
	about = "the whole stage to full white for a bar, then released — the last hit of the song, once",
	kind = "ending",
	weight = "heavy",
	tags = { "final", "white", "blast" },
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
				width = 4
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
				width = 1
			}
		},
		target = {
			Union = {
				{ Role = "Key" },
				{ Role = "Wash" },
				{ Role = "Back" },
				{ Role = "Bars" },
				{ Role = "Movers" },
				{ Role = "Beams" },
				{ Role = "Floor" }
			}
		},
		timing = {
			direction = "Forward",
			measure = 5,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
