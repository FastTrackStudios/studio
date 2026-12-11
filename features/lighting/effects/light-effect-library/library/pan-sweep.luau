-- all the beams sweeping one way together and snapping back every two bars — choruses, one wall of light moving
return {
	family = "movement",
	about = "all the beams sweeping one way together and snapping back every two bars — choruses, one wall of light moving",
	kind = "move",
	weight = "medium",
	tags = { "beams", "sweep" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", -24 } } } },
				ease = "Linear",
				transition = 0,
				width = 0.02
			},
			{
				apply = { { Delta = { { "Pan", 24 } } } },
				ease = "Linear",
				transition = 1,
				width = 0.98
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
