-- the whole stage cut to black for an instant and straight back — accents on a full stage where a bump has nowhere to go
return {
	family = "one-shot",
	about = "the whole stage cut to black for an instant and straight back — accents on a full stage where a bump has nowhere to go",
	kind = "hit",
	weight = "medium",
	tags = { "negative", "cut" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", -1 } } } },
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
