# The parts of Session's windows

Every window, dialog and panel of Session outside the arrangement and the
mixer is made of these. They are Settings' values, written once: it was the
best looking window, and its line colour is the window frame's own.

**Use a part. If the part you need is missing, add it here**, with one use
of it. A window writes no colour, radius, button height or font of its own.

## Which part

| Need | Part |
|---|---|
| Something to press | `Button`, or `Button { bar: true }` in a strip or a list's row |
| The one main action, or a button that's on | `tone: Tone::Main`. One in a window |
| Something lost for good | `tone: Tone::Danger` |
| One of several, or any of several | `Choices`: joined, the chosen ones lit. Not loose buttons |
| A yes or no beside words | `Tick` |
| Typing | `Field`: keys typed in it never reach the window |
| A line of a list that's pressed | `Item` |
| A panel that lists something (a manager, a bay) | `ListHead` and `ListRow` in a `fts-w-panel`; filter with `matches`, count with `counted` |
| A window in the middle, the rest shaded | `Dialog` |
| A panel in the corner, the rest still in use | `Corner` |
| A menu | the kit's `components::Menu` |
| One of many, chosen from a list | the kit's `components::Dropdown`, in a `DropdownRoom`. Never the page's `select`: the apps' windows don't draw it |
| A colour for something a window draws itself | `look::…` |

The window's root mounts `Parts` once.

## The values

| | In a strip or a row | In a window |
|---|---|---|
| Button height | 22 px | 28 px |
| Radius | 5 | 6 (joined choices 8, a dialog 10) |
| Text | 12 px, weight 500 | 13 px, weight 500 |

| Colour | Value | For |
|---|---|---|
| `GROUND` | `#111214` | a well, a field, a plot |
| `PANEL` | `#16171a` | a list's ground, a side list |
| `CARD` | `#1b1c20` | a dialog |
| `RAISED`, `HOVER` | `#26282d`, `#31343a` | a button, and with the pointer on it |
| `LINE` | `#2a2c31` | every line and edge |
| `TEXT`, `SECOND` | `#e8e9ec`, `#969eab` | text, and what's second to it |
| `LIT` | `#3b82f6` | on, and the main button |
| `GOOD`, `WARN`, `BAD` | `#22c55e`, `#f59e0b`, `#ef4444` | a state, never a decoration |

A window's title is 15 px, weight 600. Gaps are 8 px in a row and 12 px
between rows.

## How they behave

- **Escape** closes the window in front, and only that one. A panel that
  floats closes while the keyboard is in it; elsewhere Escape is the
  arrangement's.
- **Enter** in a dialog is its main button.
- **Tab** walks the parts, and only then do they show a ring and take Enter
  and Space. After a click, Space still plays.
- **The font is the window's**: `font-family: inherit`. Never `sans-serif`,
  which is another face on Linux.
- **What a button does is in its `title`**, not on screen.
- Nothing jumps: a window waiting for a result has the result's size.

An effect's own colours (`effect-looks`) stay the effect's.
