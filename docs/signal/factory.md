# Signal's factory library

What every Signal install starts with: old Signal's block library and its
Worship rig, ported.

- **What:** `apps/signal/factory/` holds:
  - every block preset (`presets/blocks/<kind>/`: comp, delay, eq, gate, modulation, reverb, and the captures' levels as `nam`);
  - every module preset (`presets/modules/<module>/<preset> · <variation>.json`: Time, Delay, Reverb, Amp, Drive, Core, Tone);
  - the Worship profile (`profiles/Worship.json`).

  It is made from old Signal's rig folder with `signal factory-build <old-rig-dir> apps/signal/factory` (the same conversion as `signal import-old`; what has no equivalent is in its report). No paths or names of anyone's machine: captures are named `{captures}/<amp or pedal>/<file>`.
- **The captures** (NAM files and cab IRs) are third-party, so they are not in this public repo. They live in the private FastTrackStudios/signal-factory-captures (with `SOURCES.md`: each capture's author and where it came from). `scripts/signal-factory-captures.sh` puts them in `apps/signal/factory/captures/` (git-ignored), and the Mac's and Linux's bundle scripts run it for Signal (`macos.sh`, `install-signal-linux.sh`); the iPhone app and the web have none, and their blocks say so (the web's: "Not available on the web"; `scripts/web-no-captures.sh` keeps them out of its bundle). The paths are the same in both places, so moving them into this repo later is only a move.
- **Every file named is in those bundles:** `scripts/signal-factory-check.sh <bundle>/factory` fails a bundle that lacks a file the presets or the Worship profile name (`SIGNAL_WITHOUT_CAPTURES=1` passes a build with no access to the captures). The rigs built into the program (`signal_performance::Template`) may name only files a preset names: `apps/signal/src/factory.rs` tests it. The bass rig's four are the exception, listed there. A block whose file isn't on the machine passes its sound through and says "File missing"; the top bar's warning names the file.
- **A file of the player's own** goes in its place with Choose file… on the block's panel, on a computer and in a browser (not on an iPhone). On a computer it is copied to `captures/My captures/` in Signal's home and plays in every patch of the rig that named the missing one, one step to undo. A browser keeps it in that browser alone (its Cache storage, `signal-files`), reads it first, and loads the rig again with it.
- **Shipping:** `apps/signal/Dioxus.toml` bundles `factory` into the app's Resources.
- **Installing:** at start, `src/factory.rs` installs it into Signal's home, the `{captures}` token becoming the home's `captures/` folder. It looks for the factory in `SIGNAL_FACTORY`, then the app's Resources, then beside the program, then the checkout.
- **The user's library wins:**
  - A factory file is written where the home has none.
  - It is updated only where the home's copy is still exactly what the factory last wrote (`factory/installed.json` keeps each file's FNV-1a hash).
  - A file the user changed or made (an import's `profiles/Worship.json`, say) is never overwritten.
