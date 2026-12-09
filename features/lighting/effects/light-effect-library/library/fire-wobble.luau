-- Fire: per frame. Measure 59 of the solo (the artist: "stagnant light that slowly
-- turns into wobbly and stuttery and strobey"): over its eight beats the look
-- holds still, then wobbles, then stutters in sixteenths, then strobes.
local function seed(x: number): number return (math.sin(x * 4.1414) * 43758.5453) % 1 end

return {
	family = "intensity",
	about = "a still look that turns wobbly, then stuttery, then a strobe over eight beats — a band cut under one held guitar note",
	kind = "build",
	weight = "heavy",
	tags = { "wobble", "stutter", "strobe", "cut" },
	song = "Fire",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { beats = { default = 8, min = 1, max = 32 } },
	frame = function(ctx, f, p)
		local q = math.clamp(ctx.beats / p.beats, 0, 1)        -- how far through
		local level = 1
		if q < 0.25 then
			level = 1                                               -- stagnant
		elseif q < 0.55 then
			local d = (q - 0.25) / 0.3                              -- a wobble, deepening
			level = 1 - 0.45 * d * (0.5 + 0.5 * math.sin(2 * math.pi * (ctx.secs * 3 + f.x * 0.2)))
		elseif q < 0.8 then
			local step = math.floor(ctx.beats * 4)                  -- sixteenths, some dropped
			level = if seed(step * 7 + f.chan) < 0.45 then 0.08 else 1
		else
			level = if (ctx.beats * 8) % 2 < 1 then 1 else 0        -- a 32nd strobe
		end
		return { Dimmer = { rel = level - 1 } }
	end,
}
