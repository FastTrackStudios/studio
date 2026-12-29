---
"session-app" = "minor"
"studio" = "minor"
"studio-engine" = "minor"
"comment" = "minor"
"mix-review" = "minor"
---

A mix has comments. Each is at a moment or over a range of the song, kept by its beat and its second so it stays right when the tempo changes, with who wrote it, an answer or more under it, and whether it's done. They're in the song, so everybody who has it open sees them at once, and your undo never takes back what somebody else wrote. The agent that mixes with you reads them in one call (where each is, by section and bar, and what plays there), waits for the next one, and answers under its own name: `session do review.comment …`, `review_read.list_comments`, `review_read.wait_for_comments`, and the same over MCP.
