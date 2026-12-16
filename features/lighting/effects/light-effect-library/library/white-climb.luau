-- the stage pulsing on the beat and the eighth, climbing toward white as the build is pushed — a build that grows as long as it's held
return {
	family = "intensity",
	about = "the stage pulsing on the beat and the eighth, climbing toward white as the build is pushed — a build that grows as long as it's held",
	kind = "build",
	weight = "medium",
	tags = { "build", "riser", "white-climb", "white" },
	params = {
		depth = { default = 0.8, min = 0, max = 1, about = "how hard it pulses" },
		white = { default = 0.6, min = 0, max = 1, about = "how white it climbs" },
	},
	frame = function(ctx, f, p)
		local beat = math.clamp(1 - (ctx.beats % 1) * 2, 0, 1) ^ 2
		local eighth = math.clamp(1 - ((ctx.beats * 2) % 1) * 2, 0, 1) ^ 2
		local pulse = 0.6 * beat + 0.4 * eighth
		return {
			Dimmer = { rel = p.depth * pulse },
			["ColorAdd.White"] = { rel = p.white * beat },
		}
	end,
}
