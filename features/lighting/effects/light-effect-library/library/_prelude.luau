--!strict
-- The helpers the shipped effects are written with. An effect reaches them
-- with `local fx = use("prelude")`. Everything here builds phaser data:
-- tables the show's evaluator plays, the same shape a `.session` stores.

local fx = {}

-- The role an effect is written against: it lights whatever the venue
-- binds that role to.
function fx.role(name: string)
	return { Role = name }
end

-- Timing slaved to the song's tempo, `bars` per cycle (a cycle is the step
-- table once), `spread` degrees of phase across the selection.
function fx.beat(bars: number, spread: number, direction: string?)
	return {
		speed = { Master = "Song" },
		measure = bars * 4,
		phase_spread_deg = spread,
		direction = direction or "Forward",
	}
end

-- The same, slaved to the tap master: busking rather than playback.
function fx.tapped(bars: number, spread: number, direction: string?)
	local timing = fx.beat(bars, spread, direction)
	timing.speed = { Master = "Tap" }
	return timing
end

-- Runs the step table once and holds the last step.
function fx.once(bars: number, spread: number, direction: string?)
	local timing = fx.beat(bars, spread, direction)
	timing.once = true
	return timing
end

-- One step adding `value` to `attr` (relative: it rides whatever the cue set).
function fx.delta(attr: string, value: number)
	return { apply = { { Delta = { { attr, value } } } } }
end

-- A step table of relative values on one attribute.
function fx.table(attr: string, values: { number })
	local steps = {}
	for i, v in values do
		steps[i] = fx.delta(attr, v)
	end
	return steps
end

-- A recipe on a role.
function fx.recipe(target: string, steps, timing, tricks)
	return {
		target = fx.role(target),
		steps = steps,
		timing = timing,
		tricks = tricks,
	}
end

return fx
