-- Fire (JT's Senior Recital): the bridge, the artist's measure 71: "a slow fade of red
-- oranges". The look's colour fading red to amber and back over two bars,
-- rolling across the selection (half a cycle from one end to the other).
-- A step-table recipe: rides in its look, on any Studio with the effect library.
return {
	family = "colour",
	about = "a slow fade of red oranges: red to amber and back over two bars, rolling across the selection — from Fire",
	kind = "continuous",
	weight = "light",
	tags = { "colour", "warm", "fade" },
	song = "Fire",
	recipe = {
		steps = {
			{ apply = { { Color = "Red" } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { Color = "Amber" } }, ease = "Sine", transition = 1, width = 1 },
		},
		target = { Role = "Wash" },
		timing = { direction = "Forward", measure = 8, once = false, phase_offset_deg = 0, phase_spread_deg = 180, speed = { Master = "Song" } },
	},
}
