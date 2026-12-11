-- the beams lifting off the stage and fading out as they rise, staying gone — the end of a section
return {
	family = "one-shot",
	about = "the beams lifting off the stage and fading out as they rise, staying gone — the end of a section",
	kind = "ending",
	weight = "light",
	tags = { "beams", "fade", "stop-fx" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Tilt", 0 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 30 }, { "Dimmer", -1 } } } },
				ease = "Linear",
				transition = 1,
				width = 8
			}
		},
		target = { Role = "Movers" },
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
