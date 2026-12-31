-- A made-up rig and song; the look of each section is given.
local run = workflow.begin({ name = "lighting-from-chart", args = args.told })
local function done(step)
	run = workflow.step_done({ run = run.run, step = step })
end
done("read")

local lanes = {}
for n, group in args.told.groups do
	lanes[n] = { name = group, target = { group = group } }
end
local show = lighting.start_show({ lanes = lanes })
local placements = {}
for lane = 1, #lanes do
	local aim = args.told.aims[args.told.groups[lane]]
	for _, look in args.told.sections do
		table.insert(placements, {
			lane = lane,
			at = { section = look.section, nth = look.nth },
			look = { colour = look.colour, level = look.level, position = aim },
		})
	end
end
lighting.place({ item = show.item, placements = placements })
done("program")
local check = lighting.check({ per_second = 4 })
done("check")
project_file.save_session({})
done("leave")
return { run = run, check = check, placed = #placements }
