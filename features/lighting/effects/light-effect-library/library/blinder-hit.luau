-- the blinders hitting the room white and fading over two beats — the downbeat of a last chorus, three hits at most
return {
	family = "one-shot",
	about = "the blinders hitting the room white and fading over two beats — the downbeat of a last chorus, three hits at most",
	kind = "hit",
	weight = "heavy",
	tags = { "blinder", "audience", "blast", "final" },
	recipe = {
		steps = {
			{
				apply = {
					{
						Delta = {
							{ "Dimmer", 0.5 },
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
				ease = { Curve = { accel = 1, decel = -1 } },
				transition = 1,
				width = 3
			}
		},
		target = { Role = "Audience" },
		timing = {
			direction = "Forward",
			measure = 2,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
