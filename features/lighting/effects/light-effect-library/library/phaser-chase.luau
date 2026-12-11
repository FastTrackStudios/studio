-- A grandMA3-style phaser, played per frame by the runtime: a dimmer
-- chase with a soft attack, in two mirrored wings.
return {
	family = "intensity",
	about = "a soft-attack dimmer chase running out from the centre in two wings — choruses, any rig",
	kind = "continuous",
	weight = "medium",
	tags = { "chase", "centre-out" },
	matricks = "wings 2",
	phaser = {
		speed = { beats = 4 },
		phase = { from = 0, to = 360 },
		direction = "forward",
		width = 1,
		steps = {
			{ Dimmer = 1, transition = 0.25, curve = "sine" },
			{ Dimmer = 0, transition = 1, decel = 0.5 },
		},
	},
}
