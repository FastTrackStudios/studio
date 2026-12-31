-- Three takes made up so that the best of each phrase is known.
local run = workflow.begin({ name = "comp-takes", args = args.told })
local function done(step, why)
	run = workflow.step_done({ run = run.run, step = step, leave_out = why })
end
local group = args.told.group
done("survey")

local early = pcall(workflow.step_done, { run = run.run, step = "choose" })
assert(not early, "chosen before anything was")

local function send(actions)
	for _, action in actions do
		local name = action.action
		action.action = nil
		call(`comping.{name}`, action)
	end
end
local best = comp_analysis.propose_best_comp({ group = group, phrase_bars = args.told.phrase_bars, auto = true })
send(best.actions)
done("choose")

-- Each seam where it is heard least, until none would move.
for _ = 1, 12 do
	local actions = comp_analysis.survey_seams({ group = group }).actions
	if #actions == 0 then
		break
	end
	send(actions)
end
local left = comp_analysis.survey_seams({ group = group }).seams
done("seams", if #left == 0 then "one take throughout" else nil)
project_file.save_session({})
done("leave")
return { run = run, choices = best.choices, seams = left }
