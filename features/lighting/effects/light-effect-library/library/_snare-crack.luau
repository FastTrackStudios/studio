--!strict
-- The snare crack, shared by `snare crack` and the songs' names for it.
-- Per frame, drum-reactive: every snare cracks the lamps white from the top
-- down, as far as it was hit hard (a soft hit lights only the top); a
-- crash whitens them all. Heights are the selection's own (`f.height`), so
-- it reads on towers, a truss or a wall.
--
-- Until the show feeds it hits (`ctx.hits`), it cracks on the backbeat (2
-- and 4) at full; the first hit heard switches it to the drums.
return function(o: any)
	local heard = { drums = false }
	local function amount(h: any): number
		if type(h) == "table" then return h.level or 0 end
		return h or 0
	end
	return {
		family = "colour",
		about = "every snare cracks the lamps white from the top down, as hard as it was hit; a crash whitens all of them (the backbeat until the show feeds it hits) — the backbeat on the back",
		kind = "continuous",
		weight = "medium",
		tags = { "drums", "snare", "white", "crack" },
		song = o.song,
		alias = o.alias,
		params = { reach = { default = 1.5, min = 0.5, max = 3, about = "how far down a full hit cracks" } },
		frame = function(ctx, f, p)
			local hits = ctx.hits or {}
			local s, c = amount(hits.snare), amount(hits.crash)
			if s > 0 or c > 0 then heard.drums = true end
			local snare, crash
			if heard.drums then
				snare, crash = s, c
			else
				local t = (ctx.bar_phase * 4 + 1) % 2                 -- 0 on beats 2 and 4
				snare, crash = math.clamp(1 - t * 1.6, 0, 1) ^ 0.5, 0   -- held about 0.6 of a beat
			end
			local reach = math.clamp(snare * p.reach - (1 - f.height), 0, 1)
			local w = math.max(reach, crash)
			return {
				["ColorAdd.White"] = { rel = w },
				["ColorAdd.Green"] = { rel = w },
				["ColorAdd.Blue"] = { rel = w },
				Dimmer = { rel = w * 0.5 },
			}
		end,
	}
end
