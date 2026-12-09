-- Out Of The Black: per frame. The beams fanning open to the walls and
-- shutting on their aim, mirrored about the centre of the stage, two bars a
-- cycle; the outer heads open furthest. Rides the position (relative).
return {
	family = "movement",
	about = "the beams fanning open to the walls and shutting on their aim, mirrored about the centre, two bars a cycle, the outer heads furthest — the chorus beams",
	kind = "move",
	weight = "medium",
	tags = { "beams", "fan", "symmetric" },
	song = "Out Of The Black",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { spread = { default = 45, min = 0, max = 90 }, bars = { default = 2, min = 0.5, max = 8 } },
	frame = function(ctx, f, p)
		local phase = (ctx.beats / (4 * p.bars)) % 1
		local open = 0.5 - 0.5 * math.cos(phase * 2 * math.pi)
		local reach = math.clamp(math.abs(f.x + 0.6) / 3, 0.4, 1)   -- outer heads further
		local side = if f.x < -0.6 then -1 else 1
		return { Pan = { rel = side * p.spread * reach * open }, Tilt = { rel = -12 * open } }
	end,
}
