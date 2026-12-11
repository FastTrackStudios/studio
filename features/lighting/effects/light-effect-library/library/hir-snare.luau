-- Heart Isn't Ready: per frame. "Definitely accenting the snares. Just a little
-- bit" (the artist, Verse 2 from bar 33): the snare lifts the look a little and whitens
-- it. Reads the live drums (ctx.hits.snare: a table on builds with live inputs,
-- a number before); with none heard it plays the backbeat (2 and 4).
local heard = { snare = false }

return {
	family = "intensity",
	about = "the snare lifting the look a little and whitening it (the backbeat until live hits arrive) — from Heart Isn't Ready",
	kind = "continuous",
	weight = "light",
	tags = { "drums", "snare", "follow" },
	song = "Heart Isn't Ready",
	params = { lift = { default = 0.35, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local h = ctx.hits and ctx.hits.snare
		local s = 0
		if h ~= nil then
			heard.snare = true
			s = if type(h) == "table" then (h.level or 0) else h
		elseif not heard.snare then
			local beat = ctx.bar_phase * 4
			s = math.clamp(1 - ((beat + 1) % 2) * 2, 0, 1) ^ 2
		end
		return { Dimmer = { rel = -p.lift * (1 - s) }, ["ColorAdd.White"] = { rel = s * 0.4 } }
	end,
}
