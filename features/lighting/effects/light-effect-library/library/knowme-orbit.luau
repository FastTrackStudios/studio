-- Know Me: per frame. Chorus 3, "just way more energy": the four beams
-- circling the room together, one after another a quarter turn apart, a
-- circle a bar, the tilt dipping on every kick. Rides the position.
local function hit(ctx, piece: string): number?
	local h = ctx.hits and ctx.hits[piece]
	if type(h) == "table" then return h.level or 0 end
	if type(h) == "number" then return h end
	return nil
end

return {
	family = "movement",
	about = "the four beams circling the room together a quarter turn apart, a circle a bar, dipping on every kick — from Know Me",
	kind = "move",
	weight = "medium",
	tags = { "beams", "circle", "kick" },
	song = "Know Me",
	params = { size = { default = 30, min = 0, max = 90 }, bars = { default = 1, min = 0.25, max = 8 } },
	frame = function(ctx, f, p)
		local a = 2 * math.pi * ((ctx.beats / (4 * p.bars)) % 1 + f.index * 0.25)
		local kick = hit(ctx, "kick") or 0
		return { Pan = { rel = p.size * math.cos(a) }, Tilt = { rel = p.size * 0.4 * math.sin(a) - 8 * kick } }
	end,
}
