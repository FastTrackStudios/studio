-- the beams fanning apart from the centre and closing again every two bars — choruses, symmetric rigs
return {
	family = "movement",
	about = "the beams fanning apart from the centre and closing again every two bars — choruses, symmetric rigs",
	kind = "move",
	weight = "medium",
	tags = { "beams", "fan", "symmetric" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 0 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Fan = { attr = "Pan", fan = { from = -26, to = 26 }, relative = true } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Movers" },
		timing = {
			direction = "Forward",
			measure = 8,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
