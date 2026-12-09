-- Sleeptalker: per frame. The chorus hits every quarter, and so do the
-- towers: on each beat a pair punches full and decays, the outer pair
-- (towers 1 and 4) then the inner (2 and 3), so the light swings in and
-- out on the beat. Under it the towers never drop below a third.
local function decay(t: number): number
	return math.clamp(1 - t / 0.8, 0, 1) ^ 1.6
end
return {
	family = "intensity",
	about = "a pair of towers punching on every quarter, outer pair then inner, decaying between — the chorus's four on the floor on the tower matrix",
	kind = "continuous",
	weight = "medium",
	tags = { "quarters", "pairs" },
	song = "Sleeptalker",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { floor = { default = 0.3, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local beat = math.floor(ctx.beats + 0.001)
		local outer = math.abs(f.x + 0.6) > 1.8               -- towers 1 and 4
		local mine = (beat % 2 == 0) == outer
		local level = p.floor
		if mine then level = math.max(level, decay(ctx.beat_phase)) end
		return { Dimmer = { rel = level - 1 } }
	end,
}
