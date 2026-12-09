-- Not Too Much Longer: per frame, drum-reactive. The floor follows the kit: the kick punches
-- it up from a third, the snare whitens it. Rides a look at full (relative).
-- Reads ctx.hits.<piece> as a table ({level, since, …}, the live inputs) or a
-- number (older builds); with no hits fed at all it plays the grid: kick on 1
-- and 3, snare on 2 and 4. The first hit heard switches it to the drums.
local heard = { drums = false }
local function hit(ctx, piece: string): number?
	local h = ctx.hits and ctx.hits[piece]
	if type(h) == "table" then return h.level or 0 end
	if type(h) == "number" then return h end
	return nil
end
local function decay(t: number): number return math.clamp(1 - t * 2, 0, 1) ^ 2 end

return {
	family = "intensity",
	about = "the floor punched up by every kick from a third and whitened by every snare (the grid until the show feeds it hits) — the drums on the stage edge",
	kind = "continuous",
	weight = "medium",
	tags = { "drums", "kick", "floor", "follow" },
	song = "Not Too Much Longer",
	params = { floor = { default = 0.35, min = 0, max = 1 }, scale = { default = 1, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local k, s = hit(ctx, "kick"), hit(ctx, "snare")
		if (k and k > 0) or (s and s > 0) then heard.drums = true end
		local kick, snare
		if heard.drums then
			kick, snare = k or 0, s or 0
		else
			local beat = ctx.bar_phase * 4
			kick, snare = decay(beat % 2), decay((beat + 1) % 2)
		end
		local level = math.max(p.floor, kick, snare)
		return { Dimmer = { rel = p.scale * level - 1 }, ["ColorAdd.White"] = { rel = snare * 0.6 } }
	end,
}
