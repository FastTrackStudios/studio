-- Seven Nation Army: per frame. The bridge, "a fun moment": the beams go
-- out into the room and pick people out, each head on its own slow path
-- across the audience (a Lissajous, never two heads together), pausing a
-- beat on each spot. Rides the position (relative).
return {
	family = "movement",
	about = "each beam on its own slow path across the audience, never two together, settling on people — a sing-along moment",
	kind = "move",
	weight = "light",
	tags = { "beams", "audience" },
	song = "Seven Nation Army",
	params = { pan = { default = 40, min = 0, max = 90 }, tilt = { default = 12, min = 0, max = 45 }, bars = { default = 4, min = 1, max = 16 } },
	frame = function(ctx, f, p)
		local t = ctx.beats / (4 * p.bars) * 2 * math.pi
		local k = f.index or 1
		local ease = function(x: number): number return x - math.sin(2 * x) * 0.35 end  -- lingers at the ends
		local pan = math.sin(ease(t * (1 + 0.23 * k) + k * 1.7))
		local tilt = math.sin(ease(t * (0.7 + 0.11 * k) + k * 0.9))
		return { Pan = { rel = p.pan * pan }, Tilt = { rel = p.tilt * tilt } }
	end,
}
