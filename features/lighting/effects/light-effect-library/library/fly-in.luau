-- the beams dropping from high and dim onto their focus at full over a bar — a chorus landing
return {
	family = "one-shot",
	about = "the beams dropping from high and dim onto their focus at full over a bar — a chorus landing",
	kind = "transition",
	weight = "medium",
	tags = { "beams", "landing", "mover-pop" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Tilt", 30 }, { "Dimmer", -0.6 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Tilt", 0 }, { "Dimmer", 0 } } } },
				ease = "Sine",
				transition = 1,
				width = 3
			}
		},
		target = { Role = "Movers" },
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
