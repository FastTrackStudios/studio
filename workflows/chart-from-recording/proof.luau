-- It can't be begun yet: the refusal says what it waits on.
local begun, refusal = pcall(workflow.begin, { name = "chart-from-recording", args = { title = "Made up", bars = 8 } })
assert(not begun, "it was begun")
return { class = refusal.class, message = refusal.message }
