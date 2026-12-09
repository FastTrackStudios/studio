-- DTLA Cinematic Intro: per frame. The band is in and the towers go crazy:
-- every eighth a new scattered half of the lamps snaps on, the rest punched
-- down, and the backbeat claps (beat 3, the drummer's snare when fed)
-- whiten the top rows. Rides the look (its colour stays under it).
local function noise(a: number, b: number): number
	local h = (a * 374761393 + b * 668265263) % 2147483647
	h = (h * 1274126177) % 2147483647
	return (h % 10007) / 10007
end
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
	family = "colour",
	about = "every eighth a scattered half of the lamps snaps on, the rest punched down, the claps whitening the top — a band coming in",
	kind = "fill",
	weight = "heavy",
	tags = { "chaos", "eighths", "clap" },
	song = "DTLA Cinematic Intro",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	frame = function(ctx, f, p)
		local e = math.floor(ctx.beats * 2)
		local lvl = if noise(f.chan + 99, e) < 0.55 then 1 else 0.25
		local clap
		local sn, cl = level(ctx, "snare"), level(ctx, "clap")
		if sn or cl then clap = math.max(sn or 0, cl or 0) else
			local t = (ctx.bar_phase * 4 - 2) % 4                  -- 0 on beat 3
			clap = math.clamp(1 - t * 2, 0, 1)
		end
		local h = math.clamp((f.z - 0.4) / 1.1, 0, 1)
		local w = math.clamp(clap * 1.6 - (1 - h), 0, 1)
		return {
			["ColorAdd.White"] = { rel = w },
			Dimmer = { rel = math.max(lvl, w) - 1 },
		}
	end,
}
