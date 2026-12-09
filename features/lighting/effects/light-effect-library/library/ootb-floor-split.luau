-- Out Of The Black: per-frame phaser. The front floor strips splitting from
-- the centre out to both sides on every beat, a hard front and a soft tail.
return {
	family = "intensity",
	about = "the floor splitting from the centre to both sides on every beat, a hard front and a soft tail — the chorus riff along the stage edge",
	kind = "continuous",
	weight = "medium",
	tags = { "floor", "centre-out", "beat" },
	song = "Out Of The Black",
	matricks = "ootb centre out",
	phaser = {
		speed = { beats = 1 },
		direction = "forward",
		width = 1,
		steps = {
			{ Dimmer = { rel = 0 }, transition = 0, curve = "snap" },
			{ Dimmer = { rel = -0.85 }, transition = 1, curve = "sine", decel = 0.6 },
		},
	},
}
