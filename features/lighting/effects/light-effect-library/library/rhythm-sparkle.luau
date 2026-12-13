-- A subtle random sparkle on a rhythm: on chosen beats of every bar (by default 1, the and of 2,
-- and 4) a scattered few of the fixtures (or cells) glint and fade over `length` beats, a different
-- few each time. Added over the look (relative), so the look underneath stays. The beats are the
-- song's (its tempo map), so it stays on the figure when the song follows a player.
-- b1..b4: beats in the bar (1 = the downbeat, 2.5 = the and of 2; 0 = unused).
local function noise(a: number, b: number): number
	local h = (a * 374761393 + b * 668265263) % 2147483647
	h = (h * 1274126177) % 2147483647
	return (h % 10007) / 10007
end

return {
	family = "intensity",
	kind = "continuous",
	weight = "light",
	tags = { "sparkle", "rhythm", "glimmer", "figure" },
	about = "a scattered few glinting on a rhythm (default beats 1, 2.5 and 4 of every bar), over the look — a track figure in a down chorus or an intro",
	params = {
		b1 = { default = 1, min = 0, max = 12 },
		b2 = { default = 2.5, min = 0, max = 12 },
		b3 = { default = 4, min = 0, max = 12 },
		b4 = { default = 0, min = 0, max = 12 },
		beats_per_bar = { default = 4, min = 1, max = 12 },
		share = { default = 0.3, min = 0.05, max = 1 },
		level = { default = 0.5, min = 0, max = 1 },
		white = { default = 0.35, min = 0, max = 1 },
		length = { default = 0.3, min = 0.05, max = 1 },
	},
	frame = function(ctx, f, p)
		local inbar = ctx.bar_phase * p.beats_per_bar
		local bar = math.floor(ctx.beats / p.beats_per_bar + 0.000001)
		local env, which = 0, 0
		for k, b in { p.b1, p.b2, p.b3, p.b4 } do
			if b > 0 then
				local dt = inbar - (b - 1)
				if dt >= 0 and dt < p.length then
					env = 1 - dt / p.length
					which = bar * 4 + k
				end
			end
		end
		if env <= 0 or noise(f.chan + 7, which) >= p.share then
			return { Dimmer = { rel = 0 } }
		end
		return { Dimmer = { rel = p.level * env }, ["ColorAdd.White"] = { rel = p.white * env } }
	end,
}
