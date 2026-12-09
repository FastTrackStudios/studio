-- Out Of The Black: per frame. On every beat the top lamps of each tower
-- flash and the light falls to the floor before the next beat: gravity, in
-- time with the riff. Rides the look's level (relative).
return {
	family = "intensity",
	about = "on every beat the light hits the top of each tower and falls to the floor before the next — the chorus riff on the tower matrix",
	kind = "continuous",
	weight = "heavy",
	tags = { "fall", "towers", "gravity", "riff" },
	song = "Out Of The Black",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { depth = { default = 0.9, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		-- the band's height, 1 at the top lamp (z 1.5 m) to 0 at the bottom (0.5 m)
		local h = math.clamp((f.z - 0.5) / 1.0, 0, 1)
		local front = 1 - ctx.beat_phase      -- where the light is now: top at the beat, bottom by its end
		local d = math.abs(h - front)
		local lit = math.clamp(1 - d * 3, 0, 1)
		return { Dimmer = { rel = -p.depth * (1 - lit) } }
	end,
}
