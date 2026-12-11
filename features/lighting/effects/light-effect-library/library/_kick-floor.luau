--!strict
-- The kick floor, shared by `kick floor` and the songs' names for it
-- (aliases that keep a song's settings as their defaults). Per frame,
-- drum-reactive: the kick punches the floor up from `floor`, the snare
-- whitens it (`white`, with `tint` of green and blue for a cool white).
-- Rides the look (relative), so the look's colour stays under it.
--
-- Reads `ctx.hits.<piece>` as a table ({level, since, …}) or a number
-- (older builds); until a kick or a snare is heard it plays the grid:
-- kick on 1 and 3, snare on 2 and 4. The first hit heard switches it to
-- the drums for good.
return function(o: any)
	local heard = { drums = false }
	local function amount(h: any): number
		if type(h) == "table" then return h.level or 0 end
		return h or 0
	end
	local function decay(t: number): number -- 1 at the hit, gone by half a beat
		return math.clamp(1 - t * 2, 0, 1) ^ 2
	end
	return {
		family = "intensity",
		about = "the floor punched up by every kick from a third of its look and whitened by every snare (on the grid until the show feeds it hits) — the drums, seen, on the stage edge",
		kind = "continuous",
		weight = "medium",
		tags = { "drums", "kick", "floor", "follow" },
		song = o.song,
		alias = o.alias,
		params = {
			floor = { default = 0.35, min = 0, max = 1, about = "the level between kicks" },
			scale = { default = 1, min = 0, max = 1, about = "how much of the look it rides to" },
			white = { default = o.white or 0.8, min = 0, max = 1, about = "how white a snare makes it" },
			tint = { default = o.tint or 0.6, min = 0, max = 1, about = "green and blue a snare adds with the white" },
		},
		frame = function(ctx, f, p)
			local hits = ctx.hits or {}
			local k, s = amount(hits.kick), amount(hits.snare)
			if k > 0 or s > 0 then heard.drums = true end
			local kick, snare
			if heard.drums then
				kick, snare = k, s
			else
				local beat = ctx.bar_phase * 4                   -- 0..4 through the bar
				kick, snare = decay(beat % 2), decay((beat + 1) % 2)
			end
			-- kicks come in eighths: ride between the floor and full, never
			-- to black, so a fast pattern swells rather than strobes
			local level = math.max(p.floor, kick, snare)
			return {
				Dimmer = { rel = p.scale * level - 1 },
				["ColorAdd.White"] = { rel = snare * p.white },
				["ColorAdd.Green"] = { rel = snare * p.tint },
				["ColorAdd.Blue"] = { rel = snare * p.tint },
			}
		end,
	}
end
