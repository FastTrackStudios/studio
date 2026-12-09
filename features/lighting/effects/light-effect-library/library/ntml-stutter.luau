-- Not Too Much Longer: per frame. the artist: "I want the lights to strobe 256 times
-- every quarter note. Just go crazy." A stutter in `per_beat` steps a beat
-- (16ths by default), each fixture dropping out on its own steps, the whole
-- rig landing together on every beat. Rides a look at full (relative).
local function seed(x: number): number return (math.sin(x * 12.345) * 43758.5453) % 1 end

return {
	family = "intensity",
	about = "a crazy stutter: sixteenths, each fixture dropping its own steps, everything landing together on the beat — from Not Too Much Longer",
	kind = "fill",
	weight = "heavy",
	tags = { "stutter", "sixteenths", "chaos" },
	song = "Not Too Much Longer",
	params = { per_beat = { default = 4, min = 1, max = 16 }, drop = { default = 0.4, min = 0, max = 1 }, scale = { default = 1, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local pos = ctx.beats * p.per_beat
		local step = math.floor(pos)
		local on = (pos % 1) < 0.5
		local level
		if step % p.per_beat == 0 then
			level = 1                                           -- the beat: all together
		elseif seed(step * 3.1 + f.chan) < p.drop then
			level = 0
		else
			level = if on then 1 else 0.05
		end
		return { Dimmer = { rel = p.scale * level - 1 } }
	end,
}
