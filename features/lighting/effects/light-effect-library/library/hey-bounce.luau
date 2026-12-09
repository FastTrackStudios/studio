-- Hey!: per frame, on the tower matrix. The chorus pulse: on every beat the
-- light kicks up from the floor to the top of the towers and lets go, the
-- odd and even towers on alternate beats, and the beats alternate green and
-- gold (a yellow push over the green look on beats 2 and 4).
local function tower(f): number
	for t = 1, 4 do
		if f.groups["Tower " .. t] then return t end
	end
	return 0
end

return {
	family = "intensity",
	about = "every beat the light kicks up the towers from the floor and lets go, odd and even towers trading beats, green and gold beats alternating — from Hey!",
	kind = "continuous",
	weight = "medium",
	tags = { "beat", "odd-even", "towers" },
	song = "Hey!",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig; picks lamps by room138 group names (Tower 1–4, Tower Row n)",
	params = { depth = { default = 0.75, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local beat = math.floor(ctx.beats)
		local ph = ctx.beats - beat
		local h = math.clamp((f.z - 0.5) / 1.0, 0, 1)     -- 0 at the bottom lamp, 1 at the top
		local front = math.clamp(ph * 2.5, 0, 1)            -- up to the top by 0.4 of the beat
		local lit = math.clamp(1 - math.max(0, h - front) * 4, 0, 1) * (1 - ph * 0.6)
		local t = tower(f)
		local mine = (t % 2) == (beat % 2)
		if not mine then lit *= 0.35 end
		local gold = if beat % 2 == 1 then lit else 0
		return {
			Dimmer = { rel = -p.depth * (1 - lit) },
			["ColorAdd.Red"] = { rel = gold * 0.9 },
		}
	end,
}
