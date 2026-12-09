-- Out Of The Black: per frame. Every two bars the beams are flung apart,
-- each to its own side of the stage, and pulled back to their aim over three
-- beats: a crown closing over the singer. Rides the position (relative).
return {
	family = "movement",
	about = "every two bars the beams flung out to their own side of the stage and pulled back to their aim over three beats — a crown closing over the singer in a chorus",
	kind = "move",
	weight = "medium",
	tags = { "beams", "converge", "lead" },
	song = "Out Of The Black",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { spread = { default = 40, min = 0, max = 90 } },
	frame = function(ctx, f, p)
		local t = (ctx.beats % 8)                    -- beats into the two bars
		local open = math.max(0, 1 - t / 3)          -- 1 on the downbeat, closed by beat 3
		open = open * open * (3 - 2 * open)          -- eased
		local side = if f.x < -0.6 then -1 else 1    -- the stage's centre line, between mover 2 and 3
		return { Pan = { rel = side * p.spread * open }, Tilt = { rel = -10 * open } }
	end,
}
