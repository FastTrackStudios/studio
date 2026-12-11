-- DTLA Cinematic Intro: per frame. A radio transmission: the light breaks
-- up like a signal through static, each fixture on its own scrambled
-- pattern twenty times a second, the gaps longer as the clip goes on (the
-- "radio transmission-ish sound effect" the lights build with). Rides the
-- look's level (relative): placed under a Vox FX hit, two beats long.
local function noise(a: number, b: number): number -- a fixed 0..1 for (a, b)
	local h = (a * 374761393 + b * 668265263) % 2147483647
	h = (h * 1274126177) % 2147483647
	return (h % 10007) / 10007
end

return {
	family = "intensity",
	about = "the light breaking up like a radio signal through static, every fixture on its own pattern, twenty steps a second — the transmissions in the intro",
	kind = "hit",
	weight = "light",
	tags = { "radio", "flicker", "glimmer" },
	song = "DTLA Cinematic Intro",
	params = { depth = { default = 0.9, min = 0, max = 1 }, rate = { default = 20, min = 4, max = 40 } },
	frame = function(ctx, f, p)
		local step = math.floor(ctx.secs * p.rate)
		local n = noise(f.chan + 1, step)
		local on = if n > 0.45 then 1 else 0.15 + n
		return { Dimmer = { rel = -p.depth * (1 - on) } }
	end,
}
