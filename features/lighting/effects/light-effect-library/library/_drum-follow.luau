--!strict
-- The drum follow, shared by `drum follow` and the songs' names for it
-- (Better Strangers': "as long as you're following the hits"). Per frame:
-- each hit of `piece` (0 any, 1 kick, 2 snare, 3 crash) lifts the
-- fixtures from `floor` to full and lets them fall over a beat; with
-- `spread` 1, each hit lands on one column of the selection (picked from
-- the hit's own time, so the same in every run), the lowest lamps taking
-- every hit. `tint` adds cyan to the hit, never white.
-- Hits come from `ctx.hits` (the session's hit items); a show that isn't
-- fed them pulses on the beat instead.
return function(o: any)
	local function hash(n: number): number
		local v = math.sin(n * 12.9898 + 78.233) * 43758.5453
		return v - math.floor(v)
	end
	local PIECES = { "kick", "snare", "crash" }
	return {
		family = "intensity",
		about = o.about or "follows every played drum hit (ctx.hits): each hit lifts the look from a floor and falls over a beat — a groove that follows the drummer",
		kind = "continuous",
		weight = "medium",
		tags = o.tags or { "drums", "follow" },
		song = o.song,
		alias = o.alias,
		params = {
			piece = { default = o.piece or 0, min = 0, max = 3, about = "0 any, 1 kick, 2 snare, 3 crash" },
			floor = { default = o.floor or 0.25, min = 0, max = 1 },
			spread = { default = o.spread or 0, min = 0, max = 1, about = "1: each hit on one column" },
			tint = { default = o.tint or 0, min = 0, max = 1 },
		},
		frame = function(ctx, f, p)
			local level, since, landed = 0, 99, nil
			local hits = ctx.hits
			if hits and next(hits) then
				for i, name in PIECES do
					local h = hits[name]
					if type(h) == "table" and (p.piece == 0 or p.piece == i) and (h.level or 0) > 0 then
						-- every hit to full, falling over a beat
						local s = h.since or 99
						local v = math.clamp(1 - s, 0, 1) ^ 1.5
						if v > level then level, since, landed = v, s, h.at end
					end
				end
			else
				since = ctx.beat_phase
				level = (1 - ctx.beat_phase) ^ 2
			end
			if p.spread >= 0.5 and f.height >= 0.2 and f.columns > 1 then
				local at = math.round((landed or ctx.beats - since) * 4)
				if math.floor(hash(at) * f.columns) ~= f.column then level = 0 end
			end
			local v = p.floor + (1 - p.floor) * level
			local t = p.tint * level
			return {
				Dimmer = { rel = v - 1 },
				["ColorAdd.Green"] = { rel = t },
				["ColorAdd.Blue"] = { rel = t },
			}
		end,
	}
end
