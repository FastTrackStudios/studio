-- Hey!: per frame, on the tower matrix. The drum fill into the
-- instrumental (the end of Chorus 2): the towers strobing in sixteenths and
-- climbing from the bottom row to the top over the clip (place it over the
-- fill: two beats).
return {
	family = "intensity",
	about = "the towers strobing in sixteenths and climbing bottom to top over two beats — the drum fill",
	kind = "fill",
	weight = "heavy",
	tags = { "strobe", "climb", "sixteenths" },
	song = "Hey!",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { beats = { default = 2, min = 0.5, max = 8 } },
	frame = function(ctx, f, p)
		local h = math.clamp((f.z - 0.5) / 1.0, 0, 1)
		local up = ctx.beats / p.beats
		local on = (math.floor(ctx.beats * 4) % 2) == 0
		local lit = if h <= up + 0.05 and on then 1 else 0
		return { Dimmer = { rel = lit - 1 }, ["ColorAdd.White"] = { rel = lit * 0.5 } }
	end,
}
