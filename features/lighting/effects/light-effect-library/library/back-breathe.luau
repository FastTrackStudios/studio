-- the back wall swelling gently over four bars under everything else — verses, felt not seen
return {
	family = "intensity",
	about = "the back wall swelling gently over four bars under everything else — verses, felt not seen",
	kind = "continuous",
	weight = "light",
	tags = { "breathe", "back", "verse", "ambient" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", -0.24 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Back" },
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
