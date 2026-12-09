-- Berenstein: per frame, on the tower matrix. The verses ride a hard backbeat:
-- the snare throws the odd towers up on 2 and the even towers on 4, falling
-- away over the beat, a turquoise bed under it. Reads the live drums
-- (ctx.hits.snare: a table on builds with live inputs, a number before) on top
-- of 2 and 4 off the bar, so a quiet snare still lands and a loud one hits harder.

local function tower(f): number
	for t = 1, 4 do if f.groups["Tower " .. t] then return t end end
	return 0
end

return {
	family = "intensity",
	about = "the snare throwing the odd towers up on 2 and the even towers on 4, falling away over the beat — from Berenstein",
	kind = "continuous",
	weight = "medium",
	tags = { "drums", "snare", "backbeat", "back" },
	song = "Berenstein",
	not_portable = "picks lamps by room138 group names (Tower 1–4, Tower Row n)",
	params = { bed = { default = 0.3, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local beat = ctx.bar_phase * 4                          -- 0..4 through the bar
		local h = ctx.hits and ctx.hits.snare
		local heard = if type(h) == "table" then (h.level or 0) elseif type(h) == "number" then h else 0
		local grid = math.clamp(1 - ((beat + 1) % 2), 0, 1) ^ 2   -- 2 and 4
		local s = math.max(grid * 0.8, heard)
		local which = if math.floor(beat) % 4 == 1 then 1 else 0  -- beat 2: odd towers, beat 4: even
		local mine = (tower(f) % 2) == which
		local lit = if mine then s else 0
		return { Dimmer = { rel = -(1 - p.bed) * (1 - lit) }, ["ColorAdd.White"] = { rel = lit * 0.5 } }
	end,
}
