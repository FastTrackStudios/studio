-- Out Of The Black (JT's Senior Recital): from almost black to the look over eight bars, steepening at the end — the build before a reveal
-- A step-table recipe: plays on any Studio with the effect library. The
-- lane it is placed on chooses the fixtures.
return {
	family = "one-shot",
	about = "from almost black to the look over eight bars, steepening at the end — the build before a reveal",
	kind = "build",
	weight = "heavy",
	tags = { "riser", "charge" },
	song = "Out Of The Black",
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", -0.95 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", -0.935156 } } } }, ease = "Linear", transition = 1, width = 4 },
			{ apply = { { Delta = { { "Dimmer", -0.890625 } } } }, ease = "Linear", transition = 1, width = 4 },
			{ apply = { { Delta = { { "Dimmer", -0.816406 } } } }, ease = "Linear", transition = 1, width = 4 },
			{ apply = { { Delta = { { "Dimmer", -0.7125 } } } }, ease = "Linear", transition = 1, width = 4 },
			{ apply = { { Delta = { { "Dimmer", -0.578906 } } } }, ease = "Linear", transition = 1, width = 4 },
			{ apply = { { Delta = { { "Dimmer", -0.415625 } } } }, ease = "Linear", transition = 1, width = 4 },
			{ apply = { { Delta = { { "Dimmer", -0.222656 } } } }, ease = "Linear", transition = 1, width = 4 },
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = "Linear", transition = 1, width = 4 }
		},
		target = { Role = "Wash" },
		timing = { direction = "Forward", measure = 32, once = true, phase_offset_deg = 0, phase_spread_deg = 0, speed = { Master = "Song" } },
	},
}
