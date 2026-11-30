# room

An organization's lasting place to play together: its one link, who leads it, what is loaded into it, and its guests. A contract: values, `RoomAction`, `Rooms::apply` and `RoomError`; `RoomDoc` is what a live room shares. Old Studio: `studio-core/session/room` and `engine-collab/src/room.rs` (`ROOM*`).

Not here: the pass a leader admits members by (a credential, written only by the store to the room's file), who is in the room and their roles (`session`), and connecting (`carrier`).

## Wiring

- State: not the project document. A room store (an impl: one file per room in the org's Rooms folder) holds `Rooms`; the live room's `RoomDoc` is synced while it is live.
- Actions table: contract `"room"`: `create_room`, `lead_room`, `stop_leading_room`, `load_into_room`, `guest_came` (all `Changes`), with `Refusal::Room(room::RoomError)` and no `needs_const` permission (the store checks the organization).
- A read for old `ROOM` and `ROOMS` (proposed `read.get_rooms`).
