-- the back and wash breaking up like a radio signal for a beat, every lamp on its own pattern — a transmission, a glitch, a quiet accent
return {
	family = "one-shot",
	about = "the back and wash breaking up like a radio signal for a beat, every lamp on its own pattern — a transmission, a glitch, a quiet accent",
	kind = "hit",
	weight = "light",
	tags = { "radio", "flicker", "glimmer", "scatter" },
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", -0.6 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", -0.4 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", -0.7 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = "Linear", transition = 0, width = 1 },
		},
		target = { Union = { { Role = "Back" }, { Role = "Wash" } } },
		timing = {
			direction = "Forward",
			measure = 1,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		},
		tricks = { { Shuffle = 4021 } },
	},
}
