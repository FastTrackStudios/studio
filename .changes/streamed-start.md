---
"studio-engine" = "patch"
---

Starting playback after a stopped seek now reads the first streamed samples before starting the transport. Moving the stopped cursor alone does no extra file reads.
