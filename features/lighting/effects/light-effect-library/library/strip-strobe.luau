-- the whole strip flashing at eighths in whatever colour it was — peaks only, a few bars
return {
	family = "strip",
	about = "the whole strip flashing at eighths in whatever colour it was — peaks only, a few bars",
	kind = "fill",
	weight = "heavy",
	tags = { "bars", "strobe" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.95 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Role = "Bars" },
		timing = {
			direction = "Forward",
			measure = 1,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
