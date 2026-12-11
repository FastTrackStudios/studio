-- a slow circle that dims on the far side of the arc, so the beams seem to go away and come back — verses
return {
	family = "movement",
	about = "a slow circle that dims on the far side of the arc, so the beams seem to go away and come back — verses",
	kind = "move",
	weight = "light",
	tags = { "beams", "circle", "verse" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Pan", 0 }, { "Tilt", 18 }, { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", 6.8883023 }, { "Tilt", 16.629831 }, { "Dimmer", -0.019030124 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", 12.7279215 }, { "Tilt", 12.7279215 }, { "Dimmer", -0.07322331 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", 16.629831 }, { "Tilt", 6.888302 }, { "Dimmer", -0.15432915 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ Delta = { { "Pan", 18 }, { "Tilt", -0.000000786805 }, { "Dimmer", -0.25 } } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", 16.629831 }, { "Tilt", -6.8883033 }, { "Dimmer", -0.34567088 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", 12.7279215 }, { "Tilt", -12.7279215 }, { "Dimmer", -0.4267767 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", 6.888299 }, { "Tilt", -16.629833 }, { "Dimmer", -0.4809699 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{ Delta = { { "Pan", -0.00000157361 }, { "Tilt", -18 }, { "Dimmer", -0.5 } } }
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", -6.888302 }, { "Tilt", -16.629831 }, { "Dimmer", -0.48096988 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", -12.727924 }, { "Tilt", -12.72792 }, { "Dimmer", -0.42677665 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", -16.629835 }, { "Tilt", -6.888296 }, { "Dimmer", -0.3456708 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", -18 }, { "Tilt", 0.00000021464786 }, { "Dimmer", -0.25 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", -16.62983 }, { "Tilt", 6.8883047 }, { "Dimmer", -0.15432909 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", -12.727918 }, { "Tilt", 12.727926 }, { "Dimmer", -0.07322325 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			},
			{
				apply = {
					{
						Delta = { { "Pan", -6.888302 }, { "Tilt", 16.629831 }, { "Dimmer", -0.019030109 } }
					}
				},
				ease = "Linear",
				transition = 1,
				width = 1
			}
		},
		target = { Role = "Movers" },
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
