# Presentation visual acceptance

Use this workflow to inspect the native Qt Quick/Pango presentation across the
maintained Fixture Scenarios and representative landscape viewports. Captures
are disposable human-review artifacts, not pixel-golden test inputs. Renderer,
font, and host differences must be judged against the current
[presentation design](../design/presentation.md), not treated as an automated
screenshot-difference failure.

## Generate captures

Prepare the worktree using the
[development preparation instructions](../development.md#prepare-an-existing-worktree)
and confirm capture prerequisites with `npm run dev:diagnose`. No browser
engine is involved.

Generate targeted captures with `npm run capture:presentations`, or use a
maintained capture scope with `npm run review:presentations`:

```sh
npm run review:presentations -- --output /path/to/review-output --scope focused --scenario paused --scenario playing
npm run review:presentations -- --output /path/to/review-output --scope complete
npm run review:presentations -- --list
```

- `focused`: selected scenarios at all seven maintained viewports.
- `complete`: full matrix plus typography, palette, identity, and diagnostics
  representatives (requires the licensed host fonts and glyph fallback).
- `ci-fallback`: small representative sample using packaged fonts only.

Each invocation writes PNGs, capture progress in `captures.json`, and
diagnostics in `capture.log` to a unique `presentation.*` directory beneath
`--output`. Failure or cancellation retains completed images and cleans owned
runtime resources.

For one-off review states outside the maintained Fixture Scenarios, drive the
Renderer headlessly through
[`native-session.mjs`](../../scripts/native-session.mjs) rather than adding
permanent CLI flags or environment variables solely for captures.

Settled screenshots cannot establish motion quality, distance readability,
physical display brightness/color, OLED behavior over time, or personal
aesthetic preference. Human review is required when those judgments matter.
Actual Live Capture Sessions require Roon and human-caused events.

## Maintained Fixture Scenario matrix

The canonical sources are
[`fixture-scenario-catalog.json`](../../src/shared/fixtures/fixture-scenario-catalog.json)
and [`presentation-captures.mjs`](../../scripts/presentation-captures.mjs).
Capture scopes derive their scenarios, seven peer viewports, and complete
profile from those sources. Treat all seven viewports as peers; no single size
is the visual authority.

## Typography, palette, identity, and diagnostics representatives

Beyond the Fixture Scenario matrix, the complete plan includes targeted
captures at every representative viewport:

- **Preferred typography**: requests Sitka Display for Now Playing Title (fails
  clearly if unavailable on host); supporting roles stay in packaged IBM Plex
  Sans.
- **Fallback typography**: forces packaged Libre Baskerville for Title while
  supporting roles stay in packaged IBM Plex Sans.
- **Identity baselines**: long Tracked Output and Tracked Zone names exposing
  single-line baseline alignment and defensive end ellipsis.
- **Progress early / middle / near complete**: played fractions below 20%,
  between 40-80%, and above 90% with a visible remaining track, exposing direct
  contrast, weight hierarchy, and square transition encoding.
- **Dark / light / fixed-no-art diagnostics**: exercises the diagnostics
  overlay against each palette class.
- **Light matte restraint**: synthetic light palette exposing the luminance
  ceiling without depending on a host image decoder or network.
- **Dark matte ownership**: synthetic dark palette confirming light-palette
  restraint does not flatten dark artwork or its teal accent.

Both typography representatives append `月` to Album so Pango glyph fallback is
visible. Confirm only Title changes between the two paths, supporting roles
stay in IBM Plex Sans, and `月` renders without a missing-glyph box. Confirm
the diagnostics overlay is quiet, legible, inside the field, and does not
displace content; ordinary matrix captures must stay overlay-free.

## Review checklist

Use the linked design sections as requirements; this checklist identifies
useful comparisons for affected behavior.

| Inspect | Compare against the design |
| --- | --- |
| Composition and responsive bounds | Compare ordinary and ultrawide captures for rail alignment, negative space, and clipping of artwork, metadata, shadows, and diagnostics. Check [composition and hierarchy](../design/presentation.md#composition-and-hierarchy) and the [foreground pixel-shift envelope](../design/presentation.md#motion-and-inactivity). |
| Metadata hierarchy and fitting | Compare short, long, extreme, punctuation-heavy, and missing-field metadata using [composition and hierarchy](../design/presentation.md#composition-and-hierarchy) and [typography](../design/presentation.md#typography). Look for orphan lines, crowding, incorrect font tiers, and ellipsis. |
| Synchronized lyrics | Compare Lyric Reel capacity and repeated cues, cue lengths, Intentional Blanks, missing artwork, and long mastheads against the [Synchronized Lyric Composition](../design/presentation.md#synchronized-lyric-composition). |
| Artwork fit and decoration | Compare square, non-square, missing, and unusable artwork against [artwork and palette](../design/presentation.md#artwork-and-palette). Inspect visible image bounds, border, shadow, plate alignment, and transparent reservation space without movement of the information rail. |
| Palette and determinate progress | Compare dark, light, fixed-no-art, matte, and progress representatives against [artwork and palette](../design/presentation.md#artwork-and-palette). Check text readability, fill/track separation, bright-field restraint, and retained artwork hue. |
| Presentation Status | Compare Playing, Paused, Starting, and Full-field symbols, emphasis, and anchors against [Presentation Status](../design/presentation.md#presentation-status). |
| Footer and indeterminate activity | Compare determinate progress with indeterminate activity against [composition and hierarchy](../design/presentation.md#composition-and-hierarchy) and [typography](../design/presentation.md#typography). Check rail width, timing stability, waveform symmetry, and legibility. |
| Identities | Compare ordinary, long-name, output-only, and absent identities against [composition and hierarchy](../design/presentation.md#composition-and-hierarchy) and [Full-field states](../design/presentation.md#full-field-states). Inspect baselines, separator position, independent ellipsis, and stable footer geometry. |
| Full-field grammar | Compare every condition with the copy and geometry in [Full-field states](../design/presentation.md#full-field-states). Check complete lines, stable slots, and independent identities; inspect the lower edge of `Nothing is playing` for clipping. Renew visual fit review whenever approved copy changes. |
| Diagnostics | Compare the three overlay representatives for legibility, containment, and non-displacement. Ordinary matrix captures must remain overlay-free. |

## Motion inspection

Static captures establish settled endpoints. For interactive inspection, launch
dynamic Fixture Mode (`npm run fixture`) and use Left/Right to compare against
[motion and inactivity](../design/presentation.md#motion-and-inactivity):

- Exercise playback-only updates, simultaneous playback/content changes,
  availability loss, disconnection, and rapid revisions. Look for stale
  content, mismatched artwork/metadata, or clipped transition boundaries, and
  confirm diagnostics follow the presentation without displacing it.
- Observe Starting and indeterminate activity with platform animations enabled
  and disabled against the design's timing and geometry.
- Shorten the inactivity grace period and pixel-shift cadence locally. Check
  that the background stays full-bleed and all foreground elements, including
  the shadow and diagnostics, stay within the viewport as they shift. Continue
  through playback and availability changes to check that the path continues
  and Playing and Starting stay at full opacity. Keep production defaults.

For repeatable 20-fps motion captures, list maintained examples with
`npm run capture:lyrics -- --list-examples` (see
[lyric motion captures](../development.md#lyric-motion-captures)), and compare
both normal and `--reduced-animation` runs:

| Scenarios / examples | What to verify |
| --- | --- |
| `lyrics-reel-capacity`, `lyrics-four-lines`, `lyrics-one-line` (all 7 viewports) | First-line Primary Position, modest inter-cue gaps, partial cues at faded edges, oversized text clearing the bottom fade with earlier context packed above, and unchanged normal focal size |
| `wrapping-progression` (motion, both directions) | Stable wrapping and continuous upward departure around oversized cues; intact `D-Rock`, `self-made`, and `mother‐in‐law` compounds when they fit an empty line |
| `lyrics-blank-cue` (all 7 viewports); `blank-lifecycle`, `short-blanks`, `timeline-edge-cases` (motion) | Empty Primary Position with packed context on Intentional Blanks, stable consecutive-blank holds, destination-relative seek context, and continuous promotion on lyric return |
| `artwork-updates` (motion) | Fallback arrival, repeated artwork changes, removal/failure, continuous artwork/background blending during Now Playing Transitions, and uninterrupted timing and Lyric Reel motion |
| `metadata-updates` (motion) | Missing-to-known enrichment, long grouped fitting, interrupted departure/reveal, and fading only changed ordinary or compact-masthead fields while retained fields, status, timing, and lyrics stay live |
| `selective-fields` (motion) | Same-Album replacements, Title wrapping, changed Artist/Album, palette changes, Output/Zone renaming/grouping, smooth retained-text movement, and coordinated changed-text/artwork reveals |
| `opening-lyrics` (motion) | Song replacement with lyrics present immediately or discovered mid-reveal, overlapping Now Playing and Lyric Composition Transitions, and live cue selection after short opening cues pass |

Automated checks belong at the shared fixture, layout, typography,
palette-contrast, transition, and preserved-behavior seams; do not commit PNG
goldens or add screenshot comparisons to CI.
