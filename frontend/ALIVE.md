# Aliveness Inventory

Every interactive or changing element derives its motion exclusively from `src/motion.ts` and `--dur-*` / `--ease-house` in `src/tokens.css`.

| Thing | Hover | Press | Focus | Change | Arrival | Live work | Part | Preset |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Primary & secondary buttons | Surface/tint shift (`180ms`) | `scale(0.97)` (`150ms`) | 2px `--ring` outline | Loading spinner | - | - | COSS Button | `--dur-press`, `--ease-house` |
| Top bar navigation tabs | Text ink shift | Instant switch | 2px `--ring` outline | `layoutId` underline glide | - | Active dot when running | COSS Tabs + Motion | `glide` / `instant` |
| Top bar live capsule | Width/hover feedback | Opens `Cmd+K` menu | 2px `--ring` outline | Width spring | - | Status dot + text swap | Cult Dynamic Island | `island` |
| Streaming thought strip | Surface tint | Height expand/collapse | 2px `--ring` outline | Elapsed seconds roll | - | Shimmering active label | Cult Expandable + TextShimmer + SlidingNumber | `roll` |
| Swarm progress card | - | Expands worker details | 2px `--ring` outline | Stage tracker blocks update | - | `BorderTrail` perimeter | BorderTrail + Tracker + Expandable | `reveal` |
| Status pills (`PhasePill`) | - | - | - | Morphing label characters | - | - | TextMorph | `roll` |
| Count chips (`Count`) | - | - | - | Rolling digits | - | - | SlidingNumber | `roll` |
| Focus sheets & mobile drawers | Row surface tint | Morph / drawer slide | Focus trapped in sheet | Content swap | `220ms` fade + translate | - | FocusSheet (MorphingDialog / Vaul) | `open` / `--dur-sheet` |
| ConfirmMorph destructive actions | Surface tint | Inline prompt expand | Moves to confirm button | State crossfade | - | Spinner while pending | ConfirmMorph | `glide`, `reveal` |
| View switches (`Chat` / `Live` / `Manage`) | - | Instant trigger | Shifts focus to target view | `startViewTransition` crossfade | - | - | `withViewTransition` | `--dur-swap` |
