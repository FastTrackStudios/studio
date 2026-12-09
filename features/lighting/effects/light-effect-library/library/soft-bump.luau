-- the wash and back lifting a third and settling back over half a beat — a hit at low and middle energy, felt more than seen
return {
	family = "one-shot",
	about = "the wash and back lifting a third and settling back over half a beat — a hit at low and middle energy, felt more than seen",
	kind = "hit",
	weight = "light",
	tags = { "bump", "soft-bump", "wash", "back" },
	recipe = {
		steps = {
			{ apply = { { Delta = { { "Dimmer", 0.3 } } } }, ease = "Linear", transition = 0, width = 1 },
			{ apply = { { Delta = { { "Dimmer", 0 } } } }, ease = { Curve = { accel = 1, decel = -1 } }, transition = 1, width = 3 },
		},
		target = { Union = { { Role = "Wash" }, { Role = "Back" } } },
		timing = {
			direction = "Forward",
			measure = 0.5,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		},
	},
}
