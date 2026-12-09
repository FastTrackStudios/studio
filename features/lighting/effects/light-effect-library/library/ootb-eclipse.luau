-- Out Of The Black (JT's Senior Recital): a hole of darkness travelling across the selection once a bar, the rest at its look — a verse lit but uneasy
-- A step-table recipe: plays on any Studio with the effect library. The
-- lane it is placed on chooses the fixtures.
return {
	family = "intensity",
	about = "a hole of darkness travelling across the selection once a bar, the rest at its look — a verse lit but uneasy",
	kind = "continuous",
	weight = "light",
	tags = { "negative", "chase", "ember" },
	song = "Out Of The Black",
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", -0.95 } } } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = "Sine", transition = 1, width = 3 }
		},
		target = { Role = "Wash" },
		timing = { direction = "Forward", measure = 4, once = false, phase_offset_deg = 0, phase_spread_deg = 360, speed = { Master = "Song" } },
	},
}
