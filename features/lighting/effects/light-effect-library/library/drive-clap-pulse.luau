-- Drive To LA: per frame. The break and verse 2: a dim pulse on every
-- eighth ("super, super, like, not dim almost … eighth notes") and the
-- claps (2 and 4; the drummer's snare once the show feeds `ctx.hits`)
-- standing out. Rides the look's level (relative).
-- ctx.hits.<piece> is a table ({level, since, …}, the live inputs) or a
-- number (older builds). Where the piece has no hit within two beats either
-- side (the session marks only some passages), the grid plays instead.
local function level(ctx, piece: string): number?
	local h = ctx.hits and ctx.hits[piece]
	if type(h) == "table" then
		local near = (h.since and h.since < 2) or (h.next and h.next < 2)
		return if near then h.level or 0 else nil
	end
	if type(h) == "number" then return h end
	return nil
end

return {
	family = "intensity",
	about = "a dim pulse on every eighth with the claps (2 and 4) standing out — a break or a quiet verse",
	kind = "continuous",
	weight = "light",
	tags = { "clap", "pulse", "eighths" },
	song = "Drive To LA",
	params = { base = { default = 0.2, min = 0, max = 1 }, eighth = { default = 0.45, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local e = (1 - (ctx.beats * 2) % 1) ^ 3
		local clap
		local sn, cl = level(ctx, "snare"), level(ctx, "clap")
		if sn or cl then clap = math.max(sn or 0, cl or 0) else
			clap = (1 - ((ctx.bar_phase * 4 + 1) % 2) / 2) ^ 6       -- 1 on beats 2 and 4
		end
		local level = math.max(p.base + (p.eighth - p.base) * e, clap)
		return { Dimmer = { rel = level - 1 } }
	end,
}
