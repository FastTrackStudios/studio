-- She's American: per frame. The instrumental's snaps (2 and 4): a white
-- crack on the top of every tower that drains down in half a beat. Follows
-- the drummer's snare once the show feeds `ctx.hits`; the backbeat until
-- then (so it speeds up with the tempo ramp). Adds white over the look.
-- ctx.hits.<piece> is a table ({level, since, …}, the live inputs) or a
-- number (older builds). Where the piece has no hit within two beats either
-- side (the session marks only some passages), the grid plays instead.
local function level(ctx, piece: string): number?
	local h = ctx.hits and ctx.hits[piece]
	if type(h) == "table" then
		local near = (h.since and h.since < 2) or (h.next and h.next < 2)
		return if near then h.level or 0 else nil
	end
	if type(h) == "number" then return h end
	return nil
end

return {
	family = "colour",
	about = "a white crack at the top of each tower on every snap (2 and 4), draining down in half a beat — from She's American",
	kind = "continuous",
	weight = "medium",
	tags = { "snap", "white", "crack" },
	song = "She's American",
	not_portable = "reads room positions in metres (f.x/f.y/f.z) measured on the room138 rig",
	frame = function(ctx, f, p)
		local snap
		local sn, cl = level(ctx, "snare"), level(ctx, "clap")
		if sn or cl then snap = math.max(sn or 0, cl or 0) else
			local t = (ctx.bar_phase * 4 + 1) % 2                     -- 0 on 2 and 4
			snap = math.clamp(1 - t * 2, 0, 1)
		end
		local h = math.clamp((f.z - 0.4) / 1.15, 0, 1)                -- 1 at the top lamp
		local w = math.clamp(snap * 1.5 - (1 - h), 0, 1)
		return { ["ColorAdd.White"] = { rel = w }, Dimmer = { rel = w } }
	end,
}
