-- Fire: per frame, one shot. The end (the artist: "like a fire that is just slowly
-- dying out"): from the look down to black over `beats`, guttering harder as
-- it dies, the top of the towers going first.
local function seed(x: number): number return (math.sin(x * 19.19) * 43758.5453) % 1 end

return {
	family = "one-shot",
	about = "a fire slowly dying out: from the look to black over the clip, guttering harder as it goes, the high lamps first — from Fire",
	kind = "ending",
	weight = "light",
	tags = { "fade", "fire", "outro" },
	song = "Fire",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	params = { beats = { default = 16, min = 1, max = 64 } },
	frame = function(ctx, f, p)
		local q = math.clamp(ctx.beats / p.beats, 0, 1)
		local h = math.clamp((f.z - 0.2) / 1.4, 0, 1)
		local life = math.clamp(1 - q * (1 + 0.6 * h), 0, 1) ^ 1.6
		local s = seed(f.chan)
		local gutter = 1 - (0.15 + 0.5 * q) * (0.5 + 0.5 * math.sin(2 * math.pi * (ctx.secs * (2 + 3 * s) + s)))
		return { Dimmer = { rel = life * gutter - 1 } }
	end,
}
