-- everything strobing hard for one bar, then stopping — the drop, twice a song at most
return {
	family = "one-shot",
	about = "everything strobing hard for one bar, then stopping — the drop, twice a song at most",
	kind = "hit",
	weight = "heavy",
	tags = { "strobe", "blast", "drop" },
	recipe = {
		steps = {
			{
				apply = { { Delta = { { "Strobe", 1 } } } },
				ease = "Linear",
				transition = 0,
				width = 4
			},
			{
				apply = { { Delta = { { "Strobe", 0 } } } },
				ease = "Linear",
				transition = 0,
				width = 1
			}
		},
		target = { Union = { { Role = "Beams" }, { Role = "Wash" } } },
		timing = {
			direction = "Forward",
			measure = 5,
			once = true,
			phase_offset_deg = 0,
			phase_spread_deg = 0,
			speed = { Master = "Song" }
		}
	},
}
