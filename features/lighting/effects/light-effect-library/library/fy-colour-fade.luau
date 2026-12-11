-- For You: "Subtle colour fades of, like, in and out on the towers in the
-- back … nice flowy" (the artist, the second pre-chorus): the lamps crossfading
-- between amber and a romantic pink over four bars, eased, in blocks of six
-- lamps a quarter of the cycle apart (a patchwork of pink and amber that
-- keeps trading places). A step-table recipe: it rides
-- in the look (colour palettes by name: a per-frame colour add doesn't move
-- this rig's amber).
return {
	family = "colour",
	about = "the towers crossfading between amber and pink over four bars, in blocks a quarter apart — slow and flowy",
	kind = "continuous",
	weight = "light",
	tags = { "colour", "fade" },
	song = "For You",
	recipe = {
		steps = {
			{ apply = { { Color = "Amber" } }, ease = "Sine", transition = 1, width = 1 },
			{ apply = { { Color = "Pink" } }, ease = "Sine", transition = 1, width = 1 },
		},
		target = { Role = "Wash" },
		timing = { direction = "Forward", measure = 16, once = false, phase_offset_deg = 0, phase_spread_deg = 270, speed = { Master = "Song" } },
		tricks = { { Group = 6 } },
	},
}
