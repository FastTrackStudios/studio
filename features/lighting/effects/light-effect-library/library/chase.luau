-- One point of light travelling across the wash once a bar.
local fx = use("prelude")

return {
	family = "intensity",
	about = "one point of light travelling across the wash once a bar — choruses, any rig",
	kind = "continuous",
	weight = "medium",
	tags = { "chase", "chorus" },
	params = {
		depth = { default = 0.8, min = 0, max = 1, about = "how far the fixtures the point has left drop" },
		bars = { default = 1, min = 0.0625, max = 64, about = "bars for the point to cross the selection" },
	},
	-- A full 360 of spread puts each fixture a whole cycle behind its
	-- neighbour, so one point travels rather than the rig breathing together.
	recipe = function(p)
		return fx.recipe("Wash", fx.table("Dimmer", { 0, -p.depth }), fx.beat(p.bars, 360, "Forward"))
	end,
}
