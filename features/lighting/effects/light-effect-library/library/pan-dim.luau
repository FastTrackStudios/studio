-- beams lit as they sweep one way and dark on the way back, so light only ever travels one direction — choruses
return {
	family = "movement",
	about = "beams lit as they sweep one way and dark on the way back, so light only ever travels one direction — choruses",
	kind = "move",
	weight = "medium",
	tags = { "beams", "sweep" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 0 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 9.184402 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 16.970562 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 22.173107 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 24 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 22.173107 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 16.970562 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 9.184399 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -0.0000020981465 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -9.184402 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -16.970566 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -22.173113 }, { "Dimmer", -0.9 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -24 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -22.173107 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -16.970556 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -9.184402 }, { "Dimmer", 0 } } } },
				ease = "Linear",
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
