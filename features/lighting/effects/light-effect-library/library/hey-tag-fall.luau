-- Hey!: per frame, on the tower matrix. The one-bar Tag (6 5 4 3 2 in
-- dotted eighths: beats 1, 1.75, 2.5, 3.25 and 4) stepped down all four
-- towers in sync: the top row on the first hit, the next row down on each
-- hit after, the last hit the two bottom rows. Everything else dark (the
-- look under it is full; this takes the rest away). Place it from beat 1 of
-- the Tag bar. `fill` 1 (the 5/4 Tag into the double chorus): after the
-- fifth hit the rows fill back up to the top over the held b7.
local HITS = { 0, 0.75, 1.5, 2.25, 3 }

local function row(f): number
	for r = 1, 6 do
		if f.groups["Tower Row " .. r] then return r end
	end
	return 0
end

return {
	family = "intensity",
	about = "the Tag's five hits stepping down all four towers in sync, one row a hit, the rest dark; with fill, the rows climb back up over the held chord — from Hey!",
	kind = "hit",
	weight = "medium",
	tags = { "fall", "towers", "figure" },
	song = "Hey!",
	not_portable = "picks lamps by room138 group names (Tower 1–4, Tower Row n)",
	params = { fill = { default = 0, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local b = ctx.beats
		local step = 0
		for i, h in HITS do
			if b >= h then step = i end
		end
		local r = row(f)
		local lit = 0
		if step == 5 and r >= 5 then
			lit = 1
		elseif step > 0 and r == step then
			lit = 1
		elseif step > 1 and r == step - 1 then
			lit = math.clamp(1 - (b - HITS[step]) * 3, 0, 1) * 0.5 -- the row above lets go
		end
		if p.fill > 0 and b > HITS[5] + 0.25 then
			local up = math.clamp((b - HITS[5] - 0.25) / 1.0, 0, 1) -- bottom to top in a beat
			if (6 - r) / 5 <= up then lit = 1 end
		end
		return { Dimmer = { rel = lit - 1 } }
	end,
}
