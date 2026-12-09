-- Hey!: per frame, on the tower matrix. The verse's band hits (6m, 3m, 4 in
-- dotted eighths: beat 1, the a of 1, the and of 2, tied over beat 3) as
-- three gold snaps: the outer towers, then the inner two, then all four,
-- held and fading through the tie. Place it as a clip of two beats from
-- beat 1 of a hit bar: it counts from its own start (ctx.beats).
local HITS = { 0, 0.75, 1.5 }

local function tower(f): number
	for t = 1, 4 do
		if f.groups["Tower " .. t] then return t end
	end
	return 0
end

return {
	family = "intensity",
	about = "the verse hits (beat 1, the a of 1, the and of 2) as gold snaps on the towers: outer pair, inner pair, then all four fading through the tie — from Hey!",
	kind = "hit",
	weight = "medium",
	tags = { "figure", "towers", "gold" },
	song = "Hey!",
	not_portable = "picks lamps by room138 group names (Tower 1–4, Tower Row n)",
	params = { gold = { default = 0.8, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local b = ctx.beats
		local t = tower(f)
		local outer = t == 1 or t == 4
		local lit = 0
		if b >= HITS[3] then
			lit = math.clamp(1 - (b - HITS[3]) / 2.5, 0, 1) -- all four, fading through the held 4
		elseif b >= HITS[2] then
			lit = if outer then 0.15 else 1
		elseif b >= HITS[1] then
			lit = if outer then 1 else 0.15
		end
		return {
			Dimmer = { rel = lit },
			["ColorAdd.Red"] = { rel = lit * p.gold },
			["ColorAdd.Green"] = { rel = lit * p.gold * 0.75 },
			["ColorAdd.White"] = { rel = lit * 0.4 },
		}
	end,
}
