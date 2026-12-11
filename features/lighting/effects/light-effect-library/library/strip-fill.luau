-- the bars filling from one end over a bar and staying full — the top of a section or a riser
return {
	family = "one-shot",
	about = "the bars filling from one end over a bar and staying full — the top of a section or a riser",
	kind = "build",
	weight = "light",
	tags = { "bars", "fill-up", "riser" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", -1 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Bars" },
		timing = {
			direction = "Build",
			measure = 4,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
