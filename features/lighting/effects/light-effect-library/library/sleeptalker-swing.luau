-- Sleeptalker: per frame. The beams swinging in threes for the outro: a
-- slow pendulum, one swing every three beats, mirrored about the centre so
-- the outer heads cross the inner ones; a dip of the tilt on each snare.
return {
	family = "movement",
	about = "the beams swinging like a pendulum once every three beats, mirrored about the centre, dipping on the snare — the outro's waltz-heavy swing",
	kind = "move",
	weight = "medium",
	tags = { "beams", "swing", "threes" },
	song = "Sleeptalker",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { spread = { default = 35, min = 0, max = 90 }, offset = { default = 0, min = 0, max = 2 } },
	frame = function(ctx, f, p)
		local c = ((ctx.beats - p.offset) % 6) / 6             -- there and back over two cycles of three
		local swing = math.sin(c * 2 * math.pi)
		local side = if f.x < -0.6 then -1 else 1
		local s3 = (ctx.beats - p.offset) % 3
		local dip = if s3 >= 2 then math.clamp(1 - (s3 - 2) / 0.6, 0, 1) else 0
		return { Pan = { rel = side * p.spread * swing }, Tilt = { rel = -10 * dip } }
	end,
}
