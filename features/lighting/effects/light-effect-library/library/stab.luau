-- the whole stage jumping up for an eighth and straight back — accents on a stop or a stab
return {
	family = "one-shot",
	about = "the whole stage jumping up for an eighth and straight back — accents on a stop or a stab",
	kind = "hit",
	weight = "heavy",
	tags = { "stab", "all", "blast" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", 0.9 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			},
			{
				apply = { { Delta = { { "Dimmer", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = {
			Union = {
				{ Role = "Key" },
				{ Role = "Wash" },
				{ Role = "Back" },
				{ Role = "Bars" },
				{ Role = "Movers" },
				{ Role = "Beams" },
				{ Role = "Floor" }
			}
		},
		timing = {
			direction = "Forward",
			measure = 0.5,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
