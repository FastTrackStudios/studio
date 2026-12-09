-- Seven Nation Army: (ootb kick floor, reading the live ctx.hits tables) per frame, drum-reactive. The floor follows the kit: the
-- kick punches it up from a third of its look, the snare whitens it. Rides
-- the look (relative), so the look's colour stays under it.
--
-- Until the show feeds this effect drum hits (`ctx.hits`; a show's clock
-- doesn't yet), it plays the riff's grid instead: kick on 1 and 3, snare on
-- 2 and 4. The first hit heard switches it to the drums for good.
-- ctx.hits.<piece> is a table (level, since, strength, next, next_strength):
-- read its level; a bare number (older binaries) still works.
local function amount(h: any): number
	if type(h) == "table" then return h.level or 0 end
	return h or 0
end
local heard = { drums = false }

local function decay(t: number): number -- 1 at the hit, gone by half a beat
	return math.clamp(1 - t * 2, 0, 1) ^ 2
end

return {
	family = "intensity",
	about = "the floor punched up by every kick from a third of its look and whitened by every snare (on the grid until the show feeds it hits) — the drums, seen, on the stage edge",
	kind = "continuous",
	weight = "medium",
	tags = { "drums", "kick", "floor", "follow" },
	song = "Seven Nation Army",
	params = { floor = { default = 0.35, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local hits = ctx.hits or {}
		if next(hits) ~= nil then heard.drums = true end
		local kick, snare
		if heard.drums then
			kick, snare = amount(hits.kick), amount(hits.snare)
		else
			local beat = ctx.bar_phase * 4                       -- 0..4 through the bar
			kick = decay(beat % 2)                                -- beats 1 and 3
			snare = decay((beat + 1) % 2)                         -- beats 2 and 4
		end
		-- kicks come in eighths (5 a second): ride between the floor and full,
		-- never to black, so a fast pattern swells rather than strobes
		local level = math.max(p.floor, kick, snare)
		return {
			Dimmer = { rel = level - 1 },
			["ColorAdd.White"] = { rel = snare * 0.8 },
			["ColorAdd.Green"] = { rel = snare * 0.6 },
			["ColorAdd.Blue"] = { rel = snare * 0.6 },
		}
	end,
}
