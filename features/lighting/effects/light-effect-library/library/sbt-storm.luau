-- Sad But True: per frame. "Angry storm": lightning in the towers. Every bar
-- has a chance of a strike, always on a beat the riff leans on (1, or the
-- and of 2), on one or two towers picked by the bar's number: a white
-- double flicker (on, off, brighter, gone in half a beat), the same in every
-- run of the show. Between strikes, nothing: the look underneath shows.
local function hash(n: number): number
	local v = math.sin(n * 12.9898 + 78.233) * 43758.5453
	return v - math.floor(v)
end

return {
	family = "intensity",
	about = "lightning in the towers: beat-locked white double flickers on one or two towers, a bar in two or so — an angry storm behind a silhouette",
	kind = "continuous",
	weight = "medium",
	tags = { "lightning", "storm", "towers" },
	song = "Sad But True",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { chance = { default = 0.6, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local bar = math.floor(ctx.beats / 4)
		if hash(bar) > p.chance then return { } end
		local at = if hash(bar + 7) < 0.6 then 0 else 1.5              -- beat 1 or the and of 2
		local t = (ctx.beats % 4) - at                                 -- beats since the strike
		if t < 0 or t > 0.5 then return { } end
		local tower = if f.x < -2.8 then 0 elseif f.x < -0.6 then 1 elseif f.x < 1.7 then 2 else 3
		local a, b = math.floor(hash(bar + 3) * 4), math.floor(hash(bar + 5) * 4)
		if tower ~= a and tower ~= b and f.z > 0.4 then return { } end  -- the wall always answers
		local v = if t < 0.08 then 0.8 elseif t < 0.14 then 0 elseif t < 0.3 then 1 else (0.5 - t) / 0.2
		return {
			Dimmer = { rel = v },
			["ColorAdd.White"] = { rel = v },
			["ColorAdd.Red"] = { rel = v },
			["ColorAdd.Green"] = { rel = v },
			["ColorAdd.Blue"] = { rel = v },
		}
	end,
}
