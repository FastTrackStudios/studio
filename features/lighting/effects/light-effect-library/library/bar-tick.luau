-- the bars lifting a little on every beat under the wash — verses that want a pulse without motion
return {
	family = "strip",
	about = "the bars lifting a little on every beat under the wash — verses that want a pulse without motion",
	kind = "continuous",
	weight = "light",
	tags = { "pulse", "bars", "beat" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0.12 } } } },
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
			direction = "Forward",
			measure = 2,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
