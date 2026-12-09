-- Better Strangers: per frame. "As long as you're following the hits": the
-- light follows the drums as they are played. Each hit of `piece` (kick,
-- snare, or any) lifts the fixtures from `floor` to full and lets them fall
-- over a beat; with `spread` 1, each hit lands on a different tower (picked
-- from the hit's own time, so the same in every run), the wall and floor
-- taking every hit. `tint` adds cyan to the hit, never white.
-- Hits come from `ctx.hits` (the session's hit items); a show that isn't
-- fed them pulses on the beat instead.
local function hash(n: number): number
	local v = math.sin(n * 12.9898 + 78.233) * 43758.5453
	return v - math.floor(v)
end
local PIECES = { "kick", "snare", "crash" }

return {
	family = "intensity",
	about = "follows the played snare (ctx.hits): each hit lifts one tower (a different one each hit) from a floor and falls over a beat, tinted cyan, never white; wall and floor take every hit — from Better Strangers",
	kind = "continuous",
	weight = "medium",
	tags = { "drums", "snare", "follow" },
	song = "Better Strangers",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = {
		piece = { default = 2, min = 0, max = 3 },   -- 0 any, 1 kick, 2 snare, 3 crash
		floor = { default = 0.12, min = 0, max = 1 },
		spread = { default = 1, min = 0, max = 1 },
		tint = { default = 0.5, min = 0, max = 1 },
	},
	frame = function(ctx, f, p)
		local level, since = 0, 99
		local hits = ctx.hits
		if hits then
			for i, name in PIECES do
				local h = hits[name]
				if h and (p.piece == 0 or p.piece == i) and (h.level or 0) > 0 then
					-- every hit to full, falling over a beat (level alone peaks at the hit's strength)
					local s = h.since or 99
					local v = math.clamp(1 - s, 0, 1) ^ 1.5
					if v > level then level, since = v, s end
				end
			end
		else
			since = ctx.beat_phase
			level = (1 - ctx.beat_phase) ^ 2
		end
		if p.spread >= 0.5 and f.z > 0.4 then
			local tower = if f.x < -2.8 then 0 elseif f.x < -0.6 then 1 elseif f.x < 1.7 then 2 else 3
			local at = math.round((ctx.beats - since) * 4)
			if math.floor(hash(at) * 4) ~= tower then level = 0 end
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
