# Who can reach a session, and what stops the rest

What Session, Ignition, Signal and the engine protect, from whom, and how. One
page: each line names the code or the test that keeps it true. Change the page
in the same pull request as the code.

**Protected**: music that isn't out yet (the song and its recordings), who is
in a session, account tokens, passes and keys, and the computer itself.

**Defended against**: someone on the same network; a machine that was let in
once and isn't any more; a relay, or whoever runs one; a page of another site
in the person's browser; another user of the same computer; bytes and files
that aren't what they say.

**Not defended against**, and said plainly: software running as the person;
someone at the unlocked computer; a person who was let in to edit and means
harm (undo, history and a copy are the answer); a plug-in; someone recording
what they hear; what a machine already has when it's sent away.

## The ways in

| Way | Who can reach it | Open | Who is let in | Who else can read it |
|---|---|---|---|---|
| `socket-carrier`: windows and programs of one computer | this user of this computer | while a session is shared here | the same user, with the session's pass; the folder is `0700`, the socket `0600` | nobody |
| `loopback-carrier` | this computer | in tests and tools | whoever is on this computer | this computer |
| `iroh-carrier`, `home-link`, `sound-link`, `media-link`: a person's own devices | anywhere, straight or through our relay | once a person turns it on, or while a pairing code is shown | a key the connection proved, that's paired or on the same account; each protocol by its own name, so one that came for sound can say nothing else | nobody: a relay sees keys, addresses, sizes and times, never what's said |
| `lan-carrier`: show, lights and rig controllers | the local network; a knock from beyond it isn't answered | while the app runs, until it's turned off in the app's settings | whoever proves the show's pass, which never crosses the network | the local network: what's sent is authenticated, not encrypted. It's for a network the show runs itself |
| `web-carrier`: a page as a controller | this computer; a TLS front faces the network | with the link it leads to | the same pass, checked by the same relay | nobody beyond the TLS front |
| `drive-carrier`: several people at one song | whoever Drive lets into it | while the song is open there | Drive's members and share links, as Drive says | Drive's node, which hands it on and keeps none of it |
| The engine's HTTP and MCP | this computer | while the engine runs by itself | programs here; no page of another site (`Host` and `Origin`). At an address others can reach, whoever brings the token of `--token-file`, and it won't start without one | the network it's on: put TLS in front |
| `agent-socket`, Keyflow's command socket: agents | this user of this computer | while the app runs | this user | nobody |
| `device-link`: an agent elsewhere | whoever runs the relay | once a person links the device | the same account; reading only unless its owner says more, never what destroys | the relay |

A carrier moves bytes and trusts none of them. What a copy may do to the song
is settled above it, by whoever shares the song (`session-link`'s `door`).

## The rules, and what checks them

- **A person's projects are open to their other devices only once they turn that
  on.** `Machines::on` is off at first; no endpoint answers before.
  `home-machine`: `nobody_may_do_anything_until_its_turned_on`,
  `a_machine_lets_nobody_in_until_a_person_turns_it_on`.
- **The engine listens on this computer alone.** `apps/studio/engine`:
  `it_listens_on_this_computer_alone_unless_told_another_address`,
  `an_address_others_can_reach_is_served_only_with_a_token`,
  `a_page_of_another_site_is_not_from_here`.
- **A pairing code is one meeting's.** It ends after ten minutes, one use or a
  few wrong tries. `home-link`: `knowing_where_they_meet_isnt_knowing_the_code`;
  `home-machine`: `a_proof_is_good_for_one_code_one_caller_and_one_meeting`.
- **A key that's taken away is out at once.** Forgetting a device, removing it
  from the account or signing out closes its lines, and it's still out after a
  restart. An account whose server hasn't answered for a week lets nobody in.
  `studio-assembly`:
  `the_accounts_devices_are_let_in_and_one_taken_off_is_out_at_once_and_after_a_restart`;
  `home-machine`: `one_taken_off_the_account_is_let_in_no_more_not_even_by_its_code`,
  `the_account_is_good_for_a_week_after_the_servers_last_word`.
- **Listening isn't editing.** `home-link`: `one_who_may_only_listen_changes_nothing`,
  `a_stranger_hears_nothing_at_all`.
- **A song gives away its own recordings and no other file.** `media-link`:
  `home_gives_the_songs_recordings_and_nothing_else`,
  `a_song_that_plays_a_file_from_elsewhere_gives_nobody_that_file`,
  `a_recording_stays_in_the_songs_folder_wherever_home_has_it`.
- **Bytes from outside are read within a bound and never end the program.** Each
  reader is given thousands of spoiled messages: `session-link`, `lan-carrier`,
  `web-carrier`, `home-machine`, each `no_bytes_…`. A message is at most
  `MAX_MESSAGE`, in at most `MOST_PARTS` parts, `MOST_UNFINISHED` at once; a
  device that takes nothing is let go (`iroh-carrier`, `MOST_WAITING`).
- **A frame that was changed, made up or played again ends the line.**
  `lan-carrier`: `a_changed_frame_or_one_played_again_breaks_the_seal`.

## Secrets

- Passes, codes and invitations print as their kind, never what they are
  (`Pass(…)`, `Code(…)`, `Invite(…)`), so no log or error has one.
  `socket-carrier`: `the_pass_is_never_shown`.
- A session's pass goes from one program to another by a file picked up once, of
  its owner's alone: never a command line, an environment variable or an address.
- A device's own key and a show's pass are `0600` files outside any song. An
  account's token is in memory only (`features/session/accounts/README.md`).
- **What leaves for telemetry** has no song's name, person, folder or address
  in it: `telemetry::withheld` sends text only under names listed there, and of
  an action its name alone (`nothing_a_person_wrote_goes_out`,
  `an_action_goes_by_its_name_alone`). A person can turn it off
  ([`docs/telemetry.md`](../../docs/telemetry.md)).

## On the disk

A song is plain, readable files, by choice: whoever can read the folder can read
the song. Encrypting the disk is the system's to do.

## Something isn't as this page says

Tell the maintainers privately, not in a public issue.
