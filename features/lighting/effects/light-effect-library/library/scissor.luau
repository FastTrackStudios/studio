-- odd beams tilting up as even beams tilt down while a pan wave rolls along the truss every two bars — choruses, blades crossing
return {
	family = "movement",
	about = "odd beams tilting up as even beams tilt down while a pan wave rolls along the truss every two bars — choruses, blades crossing",
	kind = "move",
	weight = "medium",
	tags = { "beams", "cross" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 5.3575683 }, { "Tilt", 4.592201 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 9.899495 }, { "Tilt", 8.485281 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 12.934313 }, { "Tilt", 11.086554 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 14 }, { "Tilt", 12 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 12.934313 }, { "Tilt", 11.086554 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 9.899495 }, { "Tilt", 8.485281 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", 5.357566 }, { "Tilt", 4.5921993 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -0.0000012239188 }, { "Tilt", -0.0000010490733 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -5.357568 }, { "Tilt", -4.592201 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -9.899496 }, { "Tilt", -8.485283 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -12.934316 }, { "Tilt", -11.086556 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -14 }, { "Tilt", -12 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -12.934312 }, { "Tilt", -11.086554 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -9.899491 }, { "Tilt", -8.485278 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = { { Delta = { { "Pan", -5.357568 }, { "Tilt", -4.592201 } } } },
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
			phase_spread_deg = 180,
			speed = { Master = "Song" }
		},
		tricks = { { Group = 2 }, { Invert = "Tilt" } }
	},
}
