-- Berenstein: per frame, on the movers. The bridge: the beams searching the
-- room in long slow arcs, the outer pair against the inner pair, a long hang
-- at each end — space before the build.
return {
	family = "movement",
	about = "the beams searching the room in long slow arcs, outer pair against inner pair, hanging at each end — from Berenstein",
	kind = "move",
	weight = "light",
	tags = { "beams", "searchlight", "open" },
	song = "Berenstein",
	params = { bars = { default = 4, min = 1, max = 16 }, pan = { default = 60, min = 0, max = 120 } },
	frame = function(ctx, f, p)
		local ph = (ctx.beats / (4 * p.bars)) % 1
		local s = math.sin(2 * math.pi * ph)
		local hang = math.sign(s) * math.abs(s) ^ 0.5
		local outer = f.index == 0 or f.index == f.count - 1
		return { Pan = { rel = p.pan * hang * (if outer then 1 else -1) }, Tilt = { rel = -10 * math.abs(hang) } }
	end,
}
