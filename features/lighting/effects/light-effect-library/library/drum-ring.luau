-- beams circling a metre round the drummer, spread so they chase each other round the kit every two bars — drum breaks
return {
	family = "movement",
	about = "beams circling a metre round the drummer, spread so they chase each other round the kit every two bars — drum breaks",
	kind = "move",
	weight = "medium",
	tags = { "beams", "drums", "circle" },
	recipe = {
		steps = {
			{
				apply = { { FocusPoint = "Drums" }, { FocusDelta = { x = 0, y = 1, z = 0 } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = 0.38268346, y = 0.9238795, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = 0.70710677, y = 0.70710677, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = 0.9238795, y = 0.38268328, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = 1, y = -0.00000008742278, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = 0.9238795, y = -0.38268343, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = 0.70710677, y = -0.7071069, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = 0.38268328, y = -0.9238797, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = -0.00000008742278, y = -1, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = -0.38268343, y = -0.92387944, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = -0.7071069, y = -0.70710653, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = -0.9238797, y = -0.38268343, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = -1, y = 0.00000017484555, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = -0.92387944, y = 0.38268375, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = -0.70710653, y = 0.70710677, z = 0 } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ FocusPoint = "Drums" },
					{ FocusDelta = { x = -0.38268343, y = 0.9238796, z = 0 } }
				},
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
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
