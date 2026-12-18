# FastTrackStudio design reference

Open **preview.html** to try the five identities in one working example. Select a product, then a song section. Everything in the preview is simulated. Open **index.html** for both versions of the design canvas. Use the version arrows to compare. Press 1 to fit, 0 to reset, or zoom in on a piece. The files work offline. Share feedback in chat by naming a piece and version.

## Assets

- [Studio](marks/studio.svg) and [Signal](marks/signal.svg) include dark plates. Use [Frame](marks/studio-transparent.svg) and [Pulse](marks/signal-transparent.svg) for transparent backgrounds.
- [Session](marks/session.svg), [Ignition](marks/ignition.svg) and [Keyflow](marks/keyflow.svg) complete the set.
- [Studio PNGs](exports/studio) and [Signal PNGs](exports/signal) include 1024 px originals and transparent versions.
- [Design decisions](decisions.md) distinguish the selected marks from proposed defaults.

The landing page is packaged from `web/site` alone. Keep its `public/_site/studio.svg` identical to `marks/studio.svg` and its `public/_site/signal.png` identical to `exports/signal/Signal-icon-180.png`.

## Use on the next screen

1. Begin with the shared surface, then raise one panel where a control group needs separation. Reserve black wells for tracks, meters and readouts. Use 1 px borders for grouping. Use a stronger visible outline for input boundaries and keyboard focus.
2. Choose one product accent per working area. Show the full palette only where several products meet, such as the cue list. Put near-black #09101A on a filled accent. Pair a selected color with a label, shape or checkmark and an accessible state.
3. Use the product accent for selection. Preserve meter thresholds and operational states across products. A green Signal control alone never means playing. Use a play symbol and label. Separate a red record circle from a red mute button with explicit REC and M labels. Use text ink for the words, with the state color on the indicator.
4. Set web headlines in Archivo 600 with tight tracking. For native controls use Inter where the host provides it, otherwise the system font. Keep tabular numerals in changing displays. Use JetBrains Mono for time, bars and dB when bundled. The supplied font licenses travel with the fonts.
5. Start with a 4 px spacing unit. In dense desktop editing use 12 px body type, 3 px corners and an 8 px inset. In stage mode allow a 44 px minimum target, 52 px for cues, 6 px control corners and clear gaps. Make primary actions operable without hovering.
6. Put glow inside the icon or a purposeful light source. Keep the workspace matte. Allow 120 ms for feedback and 200 ms for selection changes. Visual confirmation of transport or record state should be immediate. Disable decorative motion under reduced motion. Keep product marks still.

## Engineering

**tokens.json** describes the proposed roles. Run `python3 export.py && python3 preview.py` here to validate contrast and regenerate **tokens.css** and **preview.html**. The examples in the versioned canvas are snapshots. Keep them intact and use Refine Taste for new versions. The strips illustrate relative emphasis, not measured pixel coverage.

For a web prototype, include tokens.css and place `data-fts="signal"` on a container. Replace signal with studio, session, ignition or keyflow. Use `var(--fts-color-surface)`, `var(--fts-color-text)`, `var(--fts-accent)` and `var(--fts-color-on-accent)`. Scope changes to that container. Fonts are embedded in the compact preview. Consumers provide their own font loading.

For native work, map existing names before adding tokens. The console already defines surface, surface.raised, control, text, border, meter.safe, meter.warn, meter.danger and rec. Review any change to accent or selected against focus and routing behavior. The design palette is a reference, not a second production theme. Preserve the existing shared stylesheet and native theme as runtime authorities.

## Sources in Studio

- Web identity, cue controls and type come from web/site/src/products.ts, web/site/src/page.ts and web/site/public/_site/site.css.
- Console roles and spacing come from features/ui/themes/fts/themes/console/tokens.frame and features/ui/kit/theme/src/spec.rs.
- Shared CSS lives in features/ui/kit/theme/assets/fts-theme.css. Touch sizes and secondary ink come from features/signal/performance/signal-live-view/src/tablet/tokens.rs.
- The marks directory holds the five static reference SVGs. Frame and Pulse are selected design assets, independent of the current deployed bundles.
- Canvas runtime and version viewer come from ibelick/skills, extract-taste and refine-taste.
