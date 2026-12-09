-- Heart Isn't Ready: per frame, on the bars (wall and floor). "Halfway through
-- the chorus, we start doing that effect like a circular thing, using the floor
-- bars. And then that speeds up into the break … accenting the 4 corners of
-- your head" (the artist): a head of light running round the stage centre by each
-- bar's angle (the wall upstage, the floor downstage), from one lap a bar to
-- `fast` laps a bar by the end of the clip (`beats` long).
return {
	family = "intensity",
	about = "a head of light running in a circle round the stage through the wall and floor bars, speeding up over the clip — from Heart Isn't Ready",
	kind = "build",
	weight = "medium",
	tags = { "circle", "bars", "floor", "riser" },
	song = "Heart Isn't Ready",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { beats = { default = 16, min = 1, max = 64 }, fast = { default = 8, min = 1, max = 16 } },
	frame = function(ctx, f, p)
		local a = (math.atan2(f.y - 0.1, f.x + 0.6) / (2 * math.pi)) % 1
		local b = ctx.beats
		-- laps so far: rate rises linearly from 1/4 to fast/4 laps a beat
		local laps = (b + (p.fast - 1) * b * b / (2 * p.beats)) / 4
		local d = (laps - a) % 1
		local lit = if d < 0.18 then 1 - d / 0.18 else 0
		return { Dimmer = { rel = lit - 1 } }
	end,
}
