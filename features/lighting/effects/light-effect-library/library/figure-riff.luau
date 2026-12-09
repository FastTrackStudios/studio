-- Figure It Out: per frame. The chorus riff, on the grid: the drums' two-
-- bar pattern (bar A: 1, 2, 2a, 3, 3e, 3a, 4, 4a; bar B: 2, 2a, 3&, 4, 4e,
-- in sixteenths) as hits that slam full and fall in a sixteenth and a half,
-- each hit on the next tower along, so the riff runs across the back. The
-- downbeats whiten. `offset` is the beat (mod 8) the pattern's bar A starts on.
local A = { [0] = 1, [4] = 0.8, [7] = 0.7, [8] = 0.9, [9] = 0.7, [11] = 0.7, [12] = 0.9, [15] = 0.7 }
local B = { [4] = 0.9, [7] = 0.7, [10] = 0.8, [12] = 0.9, [13] = 0.7 }
local ORDER = {} -- the hits in order, for which tower each one lands on
do
	local n = 0
	for s = 0, 31 do
		local hit = if s < 16 then A[s] else B[s - 16]
		if hit then ORDER[s] = n; n += 1 end
	end
end

return {
	family = "intensity",
	about = "the chorus riff's two-bar rhythm as hits running across the towers, a sixteenth and a half each, the downbeats white — the hits at the choruses",
	kind = "continuous",
	weight = "heavy",
	tags = { "riff", "sixteenths" },
	song = "Figure It Out",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { offset = { default = 0, min = 0, max = 7 }, floor = { default = 0.25, min = 0, max = 1 }, whiten = { default = 0.6, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local pos = ((ctx.beats - p.offset) % 8) * 4             -- sixteenths into the two bars
		local level, w = p.floor, 0
		for back = 0, 1 do                                       -- this sixteenth's hit, and the one before still falling
			local s = (math.floor(pos) - back) % 32
			local hit = if s < 16 then A[s] else B[s - 16]
			if hit then
				local t = (pos - math.floor(pos)) + back              -- sixteenths since it
				local tower = ORDER[s] % 4
				local at = if f.x < -2.8 then 0 elseif f.x < -0.6 then 1 elseif f.x < 1.7 then 2 else 3  -- towers at x -3.6, -2.05, 0.75, 2.59
				local mine = at == tower or f.z < 0.4                  -- the wall and floor take every hit
				if mine and t < 1.5 then
					local v = hit * (1 - t / 1.5) ^ 1.5
					level = math.max(level, v)
					if s == 0 or s == 12 or s == 20 or s == 28 then w = math.max(w, v * p.whiten) end
				end
			end
		end
		return {
			Dimmer = { rel = level - 1 },
			["ColorAdd.White"] = { rel = w },
			["ColorAdd.Green"] = { rel = w * 0.6 },
			["ColorAdd.Blue"] = { rel = w * 0.6 },
		}
	end,
}
