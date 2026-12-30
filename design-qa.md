# Design QA — enriched prompt capabilities

**Source visual truth**

- Path: `/var/folders/5n/8bqj71ls731721nymrrw18tc0000gn/T/codex-clipboard-847cde49-f813-4369-bd28-9333c01f57e8.png`
- Pixels: 816 × 80.
- Intended use: visual inspiration for an inline icon + colored label + natural prompt copy, not a full-screen clone.

**Implementation evidence**

- Native build: `/Applications/Bob Work.app`, version 0.1.10, ad-hoc release installed on 2026-09-29.
- Native state inspected at 2398 × 1600: `avant`, `APK Reverse` (plugin) and `accessibility` (skill) rendered together in the real composer.
- Observed result: plugin text violet, skill text green, transparent token background, inline icons, matching text baseline and stable composer UI.
- The installed account had no connected integration row, so integration and agent colors are additionally covered by the explicit palette and uniqueness regression test.

**Findings**

- No P1/P2 issue remained in the tested native composer state.
- The earlier baseline lift was caused by an inline-block label with clipped overflow; the label now stays inline on the native text baseline and only the icon receives a small optical offset.
- The earlier all-blue appearance was eliminated by applying the semantic color directly to both the capability token and its label, including DOM nodes built by the rich editor.

**Required fidelity surfaces**

- Fonts and typography: implementation uses the existing application font, size and line-height; native rendering confirms the capability text shares the surrounding prompt baseline.
- Spacing and layout rhythm: tokens are natural inline text with no capsule, border, padding or colored background.
- Colors and visual tokens: every category has a unique direct text color; plugin and skill were visually confirmed together in the installed native release.
- Image quality and asset fidelity: all tokens use the product’s existing real plugin/integration/meeting icon assets; no placeholder or CSS-drawn asset was introduced.
- Copy and content: friendly names replace technical `@kind:id` directives; native recordings show their filename, while imported files and folders stay in the attachment strip.

**Full-view comparison evidence**

- Completed in the installed native app. The composer remained visible and interactive after inserting multiple capabilities; no white-screen regression occurred.

**Focused region comparison evidence**

- Completed on the first composer line: ordinary text, plugin and skill were aligned and visually distinct without token backgrounds.

**Interaction checks completed**

- Capability selection, removal and autocomplete.
- Raw directive preservation when sending.
- Multiple inline capability categories.
- Native Record audio inline vs manually uploaded audio in the upper attachment strip.
- Rich capability and recording rendering in sent user messages.

**Console errors checked**

- No visible crash or white-screen failure occurred during native insertion and editing.

**Comparison history**

- Initial pass: token label rendered above the surrounding baseline and category colors were insufficiently reliable.
- Final pass: label baseline corrected, icon optical offset reduced, and semantic colors applied inline for WebKit reliability.

**Implementation checklist**

- Desktop typecheck passed.
- Composer regression suite passed (113 tests before the final palette guard).
- Palette uniqueness regression test passed.
- Native `/Applications/Bob Work.app` release installed and visually checked.

**Follow-up polish**

- Consider shortening very long filenames after observing real-world wrapping in the native app.

final result: pass
