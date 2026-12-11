-- everything cut dead on the cue, each group's top row left glowing as the held accent — a band hit-stop, the generic Stop
return {
	family = "one-shot",
	about = "everything cut dead on the cue, each group's top row left glowing as the held accent — a band hit-stop, the generic Stop",
	kind = "stop",
	weight = "heavy",
	tags = { "hit-stop", "cut", "stop-fx" },
	params = { accent = { default = 0.2, min = 0, max = 1 } },
	frame = function(ctx, f, p)
		local top = f.rows > 1 and f.row == f.rows - 1
		local level = top and p.accent or 0
		return { Dimmer = { rel = level - 1 } }
	end,
}
