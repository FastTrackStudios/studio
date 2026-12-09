-- For You: per frame, on the tower matrix. "That orange-ish snake, like
-- romantic, pretty floaty" (the artist): a warm head of light travelling through the
-- 24 lamps in a snake (up tower 1, down tower 2, up 3, down 4), a long soft
-- tail behind it, `bars` a lap. Nothing staccato: it only ever glides.
local function cell(f): number
	-- even columns from stage right climb, odd ones fall: 0 .. cells - 1
	local k = if f.column % 2 == 0 then f.row else f.rows - 1 - f.row
	return f.column * f.rows + k
end

return {
	family = "intensity",
	about = "a warm head of light gliding through the towers in a snake, up one and down the next, a long soft tail — floaty, never staccato",
	kind = "continuous",
	weight = "light",
	tags = { "snake", "towers", "warm" },
	song = "For You",
	params = { bars = { default = 2, min = 0.5, max = 8 }, tail = { default = 8, min = 2, max = 20 }, depth = { default = 0.7, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local cells = math.max(1, f.columns * f.rows)
		local head = (ctx.beats / (4 * p.bars)) % 1 * cells
		local d = (head - cell(f)) % cells                     -- how far behind the head
		local lit = if d < p.tail then (1 - d / p.tail) ^ 1.5 else 0
		return { Dimmer = { rel = -p.depth * (1 - lit) }, ["ColorAdd.Red"] = { rel = lit * 0.3 } }
	end,
}
