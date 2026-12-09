-- She's American: per frame, one-shot. "Everything kind of explodes on the
-- second the song starts": a white burst that blows outward from the
-- centre of the stage over a beat and settles into the look over two more.
-- Adds white and level over the look.
return {
	family = "one-shot",
	about = "a white burst blowing outward from the centre over a beat and settling into the look — the song starting",
	kind = "hit",
	weight = "heavy",
	tags = { "blast", "white", "centre-out" },
	song = "She's American",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	frame = function(ctx, f, p)
		local r = math.abs(f.x) / 3.8                                  -- 0 centre .. 1 edge
		local front = ctx.beats * 1.2                                  -- the burst's edge
		local hit = if front >= r then math.clamp(1 - (ctx.beats - r / 1.2) / 2.5, 0, 1) else 0
		return { ["ColorAdd.White"] = { rel = hit }, Dimmer = { rel = hit } }
	end,
}
