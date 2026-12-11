-- the beams grazing slowly across the crowd and back over four bars — last choruses and outros
return {
	family = "movement",
	about = "the beams grazing slowly across the crowd and back over four bars — last choruses and outros",
	kind = "move",
	weight = "medium",
	tags = { "beams", "audience", "outro" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 15 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -15 } } } },
				ease = "Sine",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Beams" },
		timing = {
			direction = "Bounce",
			measure = 16,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 90,
			speed = { Master = "Song" }
		}
	},
}
