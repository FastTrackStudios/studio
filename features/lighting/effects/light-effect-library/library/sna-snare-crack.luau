-- Seven Nation Army: (ootb snare crack, reading the live ctx.hits tables) per frame, drum-reactive. The snare cracks the towers
-- white from the top down, as hard as it was hit; a crash whitens them all.
--
-- Until the show feeds this effect drum hits (`ctx.hits`), it cracks on the
-- backbeat (2 and 4) at full; the first hit heard switches it to the drums.
-- ctx.hits.<piece> is a table (level, since, strength, next, next_strength):
-- read its level; a bare number (older binaries) still works.
local function amount(h: any): number
	if type(h) == "table" then return h.level or 0 end
	return h or 0
end
local heard = { drums = false }

return {
	family = "colour",
	about = "every snare cracks the towers white from the top down, as hard as it was hit; a crash whitens all of them (the backbeat until the show feeds it hits) — the backbeat on the matrix",
	kind = "continuous",
	weight = "medium",
	tags = { "drums", "snare", "white", "crack" },
	song = "Seven Nation Army",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	frame = function(ctx, f, p)
		local hits = ctx.hits or {}
		if next(hits) ~= nil then heard.drums = true end
		local snare, crash
		if heard.drums then
			snare, crash = amount(hits.snare), amount(hits.crash)
		else
			local t = (ctx.bar_phase * 4 + 1) % 2                 -- 0 on beats 2 and 4
			snare, crash = math.clamp(1 - t * 1.6, 0, 1) ^ 0.5, 0   -- held about 0.6 of a beat
		end
		local h = math.clamp((f.z - 0.5) / 1.0, 0, 1)             -- 1 at the top lamp
		local reach = math.clamp(snare * 1.5 - (1 - h), 0, 1)     -- a soft hit lights only the top
		local w = math.max(reach, crash)
		return {
			["ColorAdd.White"] = { rel = w },
			["ColorAdd.Green"] = { rel = w },
			["ColorAdd.Blue"] = { rel = w },
			Dimmer = { rel = w * 0.5 },
		}
	end,
}
