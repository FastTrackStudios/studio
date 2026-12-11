--!strict
-- The ring out, shared by `ring out` and the songs' names for it. Per
-- frame, one shot: the look fading to black over `beats`, the lowest lamps
-- (`f.height`) last, a slow shimmer left in it like the sea going still.
return function(o: any)
	local function seed(x: number): number return (math.sin(x * 33.3) * 43758.5453) % 1 end
	return {
		family = "one-shot",
		about = "the last chord ringing out: the look fading to black over the clip, the low lamps last, a slow shimmer in it — the end of a song",
		kind = "ending",
		weight = "light",
		tags = { "fade", "ring-out", "outro" },
		song = o.song,
		alias = o.alias,
		params = { beats = { default = 16, min = 1, max = 64 } },
		frame = function(ctx, f, p)
			local q = math.clamp(ctx.beats / p.beats, 0, 1)
			local life = math.clamp(1 - q * (1 + 0.5 * f.height), 0, 1) ^ 1.4
			local s = seed(f.chan)
			local shimmer = 1 - 0.2 * (0.5 + 0.5 * math.sin(2 * math.pi * (ctx.secs * (0.5 + s) + s)))
			return { Dimmer = { rel = life * shimmer - 1 } }
		end,
	}
end
