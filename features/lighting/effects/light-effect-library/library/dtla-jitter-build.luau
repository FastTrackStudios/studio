-- DTLA Cinematic Intro: per frame. The run into Drive To LA: white flashes
-- on the eighths, doubling to sixteenths, then thirty-seconds, until the
-- strobe is so fast it reads as solid — "brighter, brighter", then still.
-- Sets white over the look (relative), and blacks between flashes.
return {
	family = "one-shot",
	about = "white flashes on the eighths doubling to sixteenths and thirty-seconds until they read as solid — the run into a still moment",
	kind = "build",
	weight = "heavy",
	tags = { "strobe", "riser", "white" },
	song = "DTLA Cinematic Intro",
	params = { beats = { default = 12, min = 2, max = 32 } },
	frame = function(ctx, f, p)
		local t = math.clamp(ctx.beats / p.beats, 0, 1)
		local per = if t < 0.34 then 2 elseif t < 0.67 then 4 elseif t < 0.9 then 8 else 16   -- flashes a beat
		local ph = (ctx.beats * per) % 1
		local on = if ph < 0.45 then 1 else 0
		local w = on * (0.4 + 0.6 * t)
		return {
			Dimmer = { rel = on - 1 },
			["ColorAdd.White"] = { rel = w },
		}
	end,
}
