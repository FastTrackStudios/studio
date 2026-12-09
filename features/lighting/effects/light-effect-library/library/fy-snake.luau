-- For You: per frame, on the tower matrix. "That orange-ish snake, like
-- romantic, pretty floaty" (the artist): a warm head of light travelling through the
-- 24 lamps in a snake (up tower 1, down tower 2, up 3, down 4), a long soft
-- tail behind it, `bars` a lap. Nothing staccato: it only ever glides.
local function cell(f): number
	local t, r = 0, 0
	for i = 1, 4 do if f.groups["Tower " .. i] then t = i end end
	for i = 1, 6 do if f.groups["Tower Row " .. i] then r = i end end
	local up = 7 - r                                   -- 1 at the bottom
	local k = if t % 2 == 1 then up else 7 - up         -- odd towers climb, even ones fall
	return (t - 1) * 6 + k - 1                          -- 0 .. 23 along the snake
end

return {
	family = "intensity",
	about = "a warm head of light gliding through the towers in a snake, up one and down the next, a long soft tail — floaty, never staccato",
	kind = "continuous",
	weight = "light",
	tags = { "snake", "towers", "warm" },
	song = "For You",
	not_portable = "picks lamps by room138 group names (Tower 1–4, Tower Row n)",
	params = { bars = { default = 2, min = 0.5, max = 8 }, tail = { default = 8, min = 2, max = 20 }, depth = { default = 0.7, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local head = (ctx.beats / (4 * p.bars)) % 1 * 24
		local d = (head - cell(f)) % 24                     -- how far behind the head
		local lit = if d < p.tail then (1 - d / p.tail) ^ 1.5 else 0
		return { Dimmer = { rel = -p.depth * (1 - lit) }, ["ColorAdd.Red"] = { rel = lit * 0.3 } }
	end,
}
