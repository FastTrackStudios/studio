-- Not Too Much Longer: per frame, one shot. The last chord ringing out: the
-- look fading to black over `beats`, the floor and the low lamps last, a slow
-- shimmer left in it like the sea going still.
local function seed(x: number): number return (math.sin(x * 33.3) * 43758.5453) % 1 end

return {
	family = "one-shot",
	about = "the last chord ringing out: the look fading to black over the clip, the low lamps last, a slow shimmer in it — from Not Too Much Longer",
	kind = "ending",
	weight = "light",
	tags = { "fade", "ring-out", "outro" },
	song = "Not Too Much Longer",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { beats = { default = 16, min = 1, max = 64 } },
	frame = function(ctx, f, p)
		local q = math.clamp(ctx.beats / p.beats, 0, 1)
		local h = math.clamp((f.z - 0.2) / 1.4, 0, 1)
		local life = math.clamp(1 - q * (1 + 0.5 * h), 0, 1) ^ 1.4
		local s = seed(f.chan)
		local shimmer = 1 - 0.2 * (0.5 + 0.5 * math.sin(2 * math.pi * (ctx.secs * (0.5 + s) + s)))
		return { Dimmer = { rel = life * shimmer - 1 } }
	end,
}
