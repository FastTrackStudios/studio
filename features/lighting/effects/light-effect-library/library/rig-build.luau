-- every layer of the rig filling light by light over four bars, then resetting — the riser into a last chorus
return {
	family = "intensity",
	about = "every layer of the rig filling light by light over four bars, then resetting — the riser into a last chorus",
	kind = "build",
	weight = "heavy",
	tags = { "riser", "fill-up", "all" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Dimmer", -0.9 } } } },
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
			Union = { { Role = "Key" }, { Role = "Wash" }, { Role = "Back" }, { Role = "Bars" } }
		},
		timing = {
			direction = "Build",
			measure = 16,
			once = false,
			phase_offset_deg = 0,
			phase_spread_deg = 360,
			speed = { Master = "Song" }
		}
	},
}
