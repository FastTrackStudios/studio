-- A kit made up so that the right answer is known: `late` samples and a turn
-- for each second microphone. Every decision an agent makes is a fixed one.
local run = workflow.begin({ name = "mix-a-kit", args = args.told })
local function done(step, why)
	run = workflow.step_done({ run = run.run, step = step, leave_out = why })
end
done("find")

-- The check refuses the step while the microphones are apart.
local early, refusal = pcall(workflow.step_done, { run = run.run, step = "align" })
assert(not early, "align was called done before anything was aligned")
assert(refusal.class == "conflict", refusal.class)

local found = {}
local block = 0
for _, piece in args.told.pieces do
	local heard = listen.align_mics({ sum = piece.sum, mics = piece.mics, hits = piece.hits, max_ms = 8 })
	for _, mic in heard.mics do
		local fix = mic.chosen
		if fix then
			local owner = { track = mic.track }
			block += 1
			local id = tostring(block)
			effects.add_block({ owner = owner, layer = "Main", block = { id = id, kind = { signal = "align" }, name = "Align" } })
			local set = function(name, value)
				effects.set_block_parameter({ owner = owner, layer = "Main", block = id, parameter = name, value = value })
			end
			set("delay_samples", fix.delay_samples)
			set("invert", if fix.invert then 1 else 0)
			for n, section in fix.allpass or {} do
				if section.q then
					set(`allpass.{n - 1}.hz`, section.hz)
					set(`allpass.{n - 1}.q`, section.q)
				else
					set("allpass.first.hz", section.hz)
				end
			end
			table.insert(found, { track = mic.track, delay_samples = fix.delay_samples, invert = fix.invert })
		end
	end
end
done("align")

edit.set_up_kit({ group = 1, folder = args.told.kit })
edit.detect({ group = 1 })
edit.level({ group = 1, whole_song = true, range_db = 3 })
done("even")

local function stage()
	gain_staging.match_loudness({
		tracks = { args.told.kit },
		span = args.told.span,
		target = { lufs = args.told.target_lufs, max_true_peak = -1 },
		control = "fader",
	})
end
stage()
done("stage")
done("gate", "no bleed in a made-up kit")
done("tone")
stage()
mix_snapshot.take_snapshot({ id = 1, name = "mixed" })
project_file.save_session({})
done("leave")
return { run = run, found = found }
