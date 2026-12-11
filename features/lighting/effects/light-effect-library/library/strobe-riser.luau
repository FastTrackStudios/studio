-- the beams' strobe climbing from nothing to full over eight bars and holding — under a riser, ended by the drop
return {
	family = "one-shot",
	about = "the beams' strobe climbing from nothing to full over eight bars and holding — under a riser, ended by the drop",
	kind = "build",
	weight = "heavy",
	tags = { "strobe", "riser" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Strobe", 0.015625 } } } },
				ease = { Curve = { accel = -1, decel = 1 } },
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0.0625 } } } },
				ease = { Curve = { accel = -1, decel = 1 } },
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0.140625 } } } },
				ease = { Curve = { accel = -1, decel = 1 } },
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0.25 } } } },
				ease = { Curve = { accel = -1, decel = 1 } },
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0.390625 } } } },
				ease = { Curve = { accel = -1, decel = 1 } },
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0.5625 } } } },
				ease = { Curve = { accel = -1, decel = 1 } },
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 0.765625 } } } },
				ease = { Curve = { accel = -1, decel = 1 } },
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Strobe", 1 } } } },
				ease = { Curve = { accel = -1, decel = 1 } },
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Beams" },
		timing = {
			direction = "Forward",
			measure = 32,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
