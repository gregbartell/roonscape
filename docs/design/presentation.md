# Presentation design

RoonScape uses an asymmetric, full-field composition that gives artwork and
Now Playing metadata distinct roles without making either side feel like a
separate panel. The composition scales fluidly across landscape displays at
1280x720 or larger. Portrait displays and smaller landscape viewports are not
part of the supported presentation range.

## Composition and hierarchy

The Now Playing Screen starts in `ArtworkLeft` layout, with artwork on the left and
the information rail on the right. In `ArtworkRight`, the information rail
starts at the left outer gutter and the artwork square ends at the right outer
gutter. Both sides of Layout Flip use the same column gap and give the artwork and its
shadow room to read as an album sleeve. The information rail has three stable
vertical regions with a compact Status Indicator, a vertically centered
Title/Artist/Album group, and a unified footer containing progress or
indeterminate activity followed by the Output and Zone identity row.

The imaginary square artwork field is the lesser of 84% of viewport height and
56% of viewport width, then is centered vertically. The continuous width cap
protects the information area on 4:3 displays without introducing a named
breakpoint or reducing artwork on wider displays.

Every information role begins on one strict left rail; no Title, credit,
status, progress, timing, activity, or identity content overhangs the gutter,
print plate, or artwork. On ultrawide displays only the Title, Artist, and Album
group is capped to a width of approximately 72% of viewport height. That
musical measure remains on the strict rail, while Status Indicator,
progress or activity, timing, and identities retain the complete utility
width.
The capped musical metadata measure stays left-aligned in `ArtworkRight`.

Status Indicator begins at a fixed responsive inset below the imaginary
square artwork field's top edge. The footer sits low in the rail but is
optically raised from the square's bottom edge. These anchors use the reserved
square and leave clearance for foreground pixel-shift within the viewport.
They remain stable for square, non-square, missing, and unusable artwork. Available
Status Screens use independent status-and-copy geometry and a
bottom-right identity anchor.

Title is the dominant text. Short single-line Titles use the calm preferred
scale shared by other fitting Titles.
Longer Titles use deterministic balanced wrapping at word boundaries, without
language parsing or content-specific breaks, and avoid a very short final line
when a better-fitting arrangement exists. The complete metadata group is
vertically centered in the middle rail region with a small upward optical
correction. Artist and Album form a close credit group beneath Title, with
Artist stronger than Album and a calibrated Title-to-credit gap. Missing
metadata closes up cleanly instead of leaving placeholders.

Preferred metadata sizes derive primarily from viewport height and then fit to
both the musical metadata measure and the vertical space between status and
footer. The planner chooses the first fitting preferred, reduced, or minimum
Title tier for the complete Title/Artist/Album group. If that group still does
not fit, one deterministic compact-credit density preserves readable Artist
and Album floors. Content ellipsizes at the end when it still exceeds bounds of
five Title lines, three Artist lines, and three Album lines. Metadata uses no
scrolling, marquee motion, pagination, or content-specific exceptions.

Progress or activity uses the complete rail width within a reserved timing
slot at the top of the unified footer. The slot fits the taller timing variant
and retains its height when timing is absent. Status and timing availability
changes leave unchanged artwork and metadata bounds and wrapping stable,
including during crossfades and within the Lyrics Layout.
The identity row follows at a responsive gap and contains two compact
inline phrases separated by a small muted dot: `OUTPUT <Tracked Output>` and
`ZONE <Tracked Zone>`. Each semibold uppercase label uses slight positive
tracking and shares one baseline with its name. Labels and the separator retain muted ink;
names use a 55% sRGB interpolation from the native palette’s muted ink toward
its focal ink. This preserves artwork-derived hue and neutral restraint while
giving names priority over labels in both Now Playing layouts and Status
Screens. Other palette roles retain their colors. The two phrases receive bounded
shares of the row, so names ellipsize independently without moving the
separator or footer. Status Indicator, timing, and activity copy derive
their sizes from viewport height while preserving readable floors. Identity
size also respects a viewport-width ceiling so ordinary names remain complete
on tall displays. At
3840×2160, Artist is approximately 68 px, Album 56 px, Status Indicator
58 px, elapsed and remaining time and both activity lines 56 px, and identity
names 52 px. Identity labels remain subordinate at approximately 46 px, while
the muted separator scales to approximately 10 px. Status Screens
use their own status and identity sizes, with television-scale caps aligned to
the same utility hierarchy.

The composition uses the complete landscape field without letterboxing.
Artwork and metadata keep their relative emphasis on ordinary, tall, wide,
and high-resolution displays rather than treating one viewport as canonical.
The peer acceptance set is exactly 1280×720, 1600×900, 1600×1200, 1920×1200,
2560×1080, 3840×2160, and 3840×2400; all seven viewports carry equal design
authority.

## Lyrics Layout

When the Lyric Feed supplies a relevant timed cue, the Now Playing Screen
temporarily gives the current lyric the central role. The artwork remains the
same persistent object but yields space: its square becomes the lesser of 68%
of viewport height and 42% of viewport width. Status Indicator and the
unified footer retain their vertical anchors and travel with the information rail. A compact Title/Artist
masthead replaces the ordinary Title/Artist/Album group; Album is omitted in
this layout.

The Lyrics Layout follows the active Layout Flip state.
In `ArtworkRight`, the artwork's right edge and the rail's left edge stay
anchored to their outer gutters as the artwork square interpolates between
ordinary and compact sizes. The Lyric Reel and compact Title and Artist use
the wider information rail on both sides. The masthead uses the same
typography and truncation rules in each side.

The active Cue is the room-scale focal point on the information rail. Its first
line lands at the fixed viewport-specific Primary Position, independently of
the reel's lower extent; subsequent lines extend below it. The Lyric Reel packs
earlier cues above and upcoming cues below, using the available space rather
than a fixed cue count. Normal internal line spacing and modest inter-cue gaps
keep each Cue distinct.

Each cue retains its fitted size and wrapping in earlier, active, and upcoming
roles. The preferred size is 96 px at a viewport height of 2160 px, scaled
proportionally with viewport height, rounded to whole pixels, and limited to
42–118 px. The active cue has a clearly distinguishable foreground color;
earlier and upcoming cues share one comfortably readable supporting color.
A clear lightness difference establishes activation, with hue reinforcing it
when useful. Hue alone must not carry the distinction. Activation changes no
glyph size, weight, or spacing and adds no accent rule or backdrop.

Short fades at the top and bottom allow partial cues to enter and leave
progressively; cues do not overlap or escape the lyric column into the masthead
or footer. The clearance from the lower fully transparent edge to the reserved
progress-bar top matches the clearance from the compact Title/Artist block to
the upper fully transparent edge. Timing availability does not change that
lower boundary. During composition travel, the upper edge follows the masthead
while the lower fade remains above all footer activity; parent clipping must
not truncate the fade.

A settled Blank Cue packs available earlier and upcoming nonblank
cues around an empty Primary Position, even after a tall cue, using the same
bounds, surrounding emphasis, partial-cue clipping, and edge fades as the
nonblank Lyric Reel. Blank Cues retain an empty row as earlier and
upcoming context, including throughout handoffs. Consecutive blanks share one
row and retain that arrangement without
repeated lifts or additional empty rows, including on direct seeks. Leading blanks
are ignored and all-blank timelines retain the ordinary Now Playing Screen.
Interior Blank Cue runs shorter than two seconds (measured from the first blank
in a consecutive run to the following nonblank Cue) are omitted as
non-structural brief pauses, so the preceding nonblank Cue remains emphasized
until the direct handoff into the next nonblank Cue. Interior Blank Cue runs of
two seconds or longer and trailing Blank Cues remain full Blank Cues. Every
retained Cue, including a Blank Cue, activates at its source timestamp. Handoffs
into and out of blanks finish at their source timestamps. Short intervals
shorten the handoff so each cue reaches its settled endpoint on time.

Cues retain their complete text in every role, with no excerpts, rendered-line
cap, or lyric ellipsis. When a complete cue would exceed the area below the
Primary Position and above the bottom fade, fit it using the full column width.
Establish wrapping before motion and scale the whole cue together; exceptional
fitting may reduce it below the preferred-size limits. Otherwise retain the
preferred size. Do not reduce size to retain more context or change fitted size
and wrapping between roles. Surrounding cues pack around the displayed active
bounds. All lines remain active together; fitting never moves the Primary
Position.

Keep a hyphenated word together when it fits on an otherwise empty lyric line.
If it does not fit at the end of the current line, move the whole word to the
next line, accepting unused space on the preceding line rather than reducing
the cue's font size just to avoid that break. Preserve supplied text and
explicit line breaks, the existing whole-cue fitting rules, and the shared
fitted layout used by focal and context cues.

Protect ordinary hyphens (`-`) and typographic hyphens (`‐`) joining word
segments. Spaced hyphens and en/em dashes retain their normal wrapping rules.
If a complete hyphenated word is wider than the lyric column, permit wrapping
within that word, preferring its existing hyphens as break points. If an
individual segment is still too wide, allow normal emergency wrapping within
it. Preserve the complete text and determine these breaks before animation so
they remain stable throughout composition transitions and cue handoffs.

Same-identity lyric entry and exit animate persistent artwork and information
rail geometry in place. Title and Artist words move and resize between their native ordinary and compact
masthead positions over 580 ms, without duplicating artwork, Status Indicator,
or footer. Word occurrences retain their identities as wrapping changes; native
shaping and truncation determine visible text at both endpoints. Omitted words
travel toward the corresponding ellipsis while fading, or emerge from it.
Album follows Artist's origin displacement at its existing size while fading
from the start of metadata movement. The entire Lyric Reel rolls upward from
below its viewport on entry and downward on exit, with no additional cue or
whole-reel fade. A shared upper clipping boundary keeps lyrics below visible
moving metadata, including multiline bounds and glyph overhangs. The edge
fades keep their depths, the lower edge maintains its footer clearance, and
the settled Primary Position remains fixed.
Preparation starts three seconds before the first nonblank cue's timestamp,
using only the available time when the track starts or the timeline arrives
later. A cue at zero activates immediately, and cue arrival may overlap the
geometry movement. Preparation never delays cue activation.

Once preparation starts, keep preparing the same timeline if the first
reported position falls before the preparation window or Starting or Paused
repeats an earlier tick. Cue timing follows Reported Timing immediately,
even when an active Cue returns to preparation.
A seek in either direction clears preparation when it lands before the window.

Internal gaps and blanks retain one continuous composition interval, ending
after the hold following the final timeline entry, including trailing blanks.

Natural Cue Handoffs use Reel Lift: the incoming Cue rises into the Primary
Position while the outgoing cue becomes quieter context above it. Every cue
retains its timed identity, including repeated identical text. Position and
semantic color transfer together with stable fitted wrapping and glyph size,
without a missing-focus interval. Outgoing cues remain visible while their
geometry intersects the lyric area, including handoffs into and out of
oversized cues. Handoffs follow playback position, beginning up to 483.6 ms
before a nonblank cue or 343.2 ms before a Blank Cue. Position and
emphasis reach their destination at the cue's timestamp. A handoff starts no
earlier than the preceding cue's timestamp, or track position zero for the
first cue. Pausing freezes its phase; resuming continues from that position.
Seeks, late timelines, and timing corrections install the phase corresponding
to the destination position immediately, without replaying skipped motion.
Reduced animation retains the current cue's settled state until the next
timestamp.

External seeks and timeline revisions install destination-relative cue state
directly. When Reported Timing relocates playback, the first frame showing
that position also shows its lyric destination: clear the entire old reel
outside the Lyrics Layout, or install the destination's active
cue, Blank Cue, or preparation state immediately. Starting before the
timing reset does not itself clear lyrics.

Boundary crossings retain the 580 ms Lyrics Layout transition and metadata
movement. After a seek or restart, the lyric area may briefly be empty
while layout geometry settles; the old passage does not linger or fade.
Natural exit after the final lyric hold rolls the reel downward. Interrupted
layout movement retargets from its current geometry. The platform's
reduced-animation preference and deterministic Fixture Screenshot behavior
suppress motion while preserving the complete Lyric Reel.

## Artwork and palette

Artwork composition always reserves the same imaginary square field. Supplied
artwork is shown completely within that square: square images fill it, while
non-square images are centered and contained without cropping. The unused area
around a supplied non-square image is transparent. Its visible surface,
responsive one-to-two-pixel border, and shadow follow the contained image
rectangle rather than revealing the reserved square. Square supplied artwork
keeps the same framed appearance. When Now Playing metadata exists without
usable artwork, a restrained square field preserves the composition without
inventing an icon or label.

One solid accent print plate sits behind the visible decorated artwork
rectangle at a deliberately misregistered responsive down-and-right offset in
both Layout Flip states. The outer gutters leave room for the plate and shadow
throughout the foreground pixel-shift envelope. At 3840×2160 the offset is
approximately 24 px right and 16 px down. Supplied
non-square artwork receives a matching non-square plate centered on the same
visible bounds before the offset is applied; the imaginary square reservation
and every information-rail anchor remain unchanged. Missing or unusable artwork
keeps a square plate behind its quiet square field. The plate stays fully
opaque, flat, crisp, square-cornered, and unblurred. The responsive keyline and
quieter artwork-surface shadow remain attached to the visible artwork
rectangle; the shadow does not move behind the combined artwork-and-plate
stack. No additional plates, registration marks, grain, rotation, or depth
effects are part of the presentation.

Usable artwork supplies the color basis for the complete presentation,
including its background, artwork field, metadata field, text, accent,
progress, and diagnostics roles. By default, the Renderer considers both dark
and light palettes. Set `oledProtection.darkPaletteOnly` to `true` in
Configuration to restrict selection to dark candidates while retaining
artwork-derived hues, the foreground contrast hierarchy, and the accent print
plate. The setting defaults to `false`. Presentations without usable artwork
use the fixed navy, coral, and cream palette in either mode. Its foreground
shades support the same active-cue distinction and supporting-text restraint
as artwork-derived palettes.

Selected role colors are deterministic for a given artwork and palette
preference. With the same preference, replaying a track or playing another
track with identical artwork produces the same role colors.
Track metadata, playback history, and cue text do not alter the selected
palette. Cues acquire the stable active and context colors as their roles
change through the existing handoff.

The background extends the artwork's atmosphere while presenting the artwork
without distracting from it. It is a composed surrounding field rather than
a literal continuation of the image. The gradient is usually apparent, but
nearly solid results are valid when they better support the artwork.

The artwork's average brightness does not dictate a light or dark result.
Large fields may combine two artwork-derived color families. An expressive
color occupying a meaningful region may establish the atmosphere even when
it is not the dominant color; tiny logos and badges must not drive the field.
Smaller distinctive details can still supply accents. Brightness and
saturation may change substantially to support the composition, while colors
remain recognizably connected to the artwork. Neutral and nearly neutral
artwork keeps restrained fields, text, and accents without inventing hues or
turning weak casts into vivid colors.

The artwork-derived gradient uses stable geometry across revisions: the
artwork field holds through approximately the first fifth, transitions near
the middle, and reaches the metadata field at the far edge. The 112-degree
gradient in `ArtworkLeft` mirrors horizontally to 68 degrees in
`ArtworkRight`, keeping each field color behind its own content. A luminance
ceiling compresses only light results that would
otherwise approach a room-filling near-white field. The calibrated reduction
is approximately 8–12% at the bright end and preserves the artwork's hue and
chroma; it does not neutralize dark or teal-heavy palettes.

Foreground color contributes to the artwork's atmosphere along a spectrum
from restrained ink to expressive color, according to the artwork. The active
cue may use a different artwork-derived hue family from the background or
context text. Do not invent a complementary hue merely to create emphasis.
Neutral artwork retains a restrained foreground.

Immediate distinction between the active cue and its surrounding cues takes
priority over broader foreground hierarchy. The active cue leads the
foreground while surrounding cues remain comfortably readable from the
listening position. Utility information recedes. Text, print plate,
Status Indicator, progress, and identity roles may use separate colors
where sharing would compromise this composition.

Contrast ratios guide color selection and remain open to visual calibration;
no existing numeric target is an immutable requirement. Assess active/context
separation independently from each role's readability against its local
background. Preserve strong active-cue readability while allowing surrounding
cues and utility information to use lower contrast when they remain
comfortably readable. This color hierarchy does not change typography,
placement, cue handoff motion, or the Lyric Reel's edge fades.

Determinate progress uses a field-relative neutral track rather than a text
role. Working contrast references are approximately 1.5–2:1 for the track against
the local metadata field and at least 3:1 for the artwork-derived fill against
the track; these remain subject to visual calibration. The fill-to-track ratio is a preferred target, not a hard requirement.
Visually reviewed exceptions are acceptable when both the filled and remaining
portions read clearly. Do not sacrifice the remaining track's visibility
against the surrounding field solely to reach the preferred fill-to-track
ratio. Judge text readability separately from progress visibility.

Status Indicator uses an artwork-derived accent without assigning fixed
hues to playback or availability conditions. Playing and Starting use its
full form without a glow or halo; Paused uses a muted and desaturated form.
The status accent need not equal the print plate, progress, or active-cue
color and must respect the foreground hierarchy. The fixed no-art palette
supplies the same roles when artwork is unavailable. Strong color emphasis
serves the active cue, print plate, active Status Indicator, determinate
progress fill, and indeterminate activity according to their roles.

### Pigment Currents background

Pigment Currents extends the artwork's atmosphere with six soft color pools
circulating on two overlapping elliptical currents. One sweeps from behind
the ordinary artwork reservation toward the far edge, and the other spans
the stage. The Renderer derives the pools from meaningful color pockets in
the same artwork sample used for the presentation palette. Regions smaller
than about 1.5% of the cover do not seed pools. Each pool blends its home color
with color sampled by a probe that wanders within its home region whenever the
region has room for the probe filter, or holds its home color for very narrow
regions. When the cover yields too few pockets, palette field colors supplement
them, preserving the restrained hues of neutral or single-tone artwork.

The pools stretch along their direction of travel and fold into the
three-stop gradient through a gentle flow warp. Overlapping pools add a
subtle glow. The gradient anchors lightness in OKLab, preserving light and
dark palette polarity and the dark field required by
`oledProtection.darkPaletteOnly`.
A wide feathered transition eases lightness variation from behind the compact
artwork across the gap and into the Lyric Reel, where gentle hue and chroma
motion remain visible. The OKLab contrast envelope preserves hue and keeps
each Pigment Currents field at least 7:1 against its own palette's active Cues
and 3.5:1 against its supporting Cues after upsampling and dithering, before
cross-field reveal blending and inactivity dimming. The ordinary artwork
reservation anchors circulation, and the same rail calming applies in both
layouts. Entering or leaving Lyrics Layout leaves the background's geometry,
colors, and motion continuous.

Each lap takes approximately 30 to 50 seconds. The artwork sample determines
the pools' lanes, periods, and starting phases. A single monotonic animation
clock supplies the phase for all visible backgrounds. Seeks, track changes,
compatible updates, Lyrics Layout transitions, and Layout Flips preserve that
clock. Consecutive tracks with identical artwork continue the same currents
without a jump or restart.

| Condition | Background |
| --- | --- |
| Playing or Starting on a Now Playing Screen with usable artwork (animation enabled) | Pigment Currents advances at the display-paced cadence. |
| Paused on a Now Playing Screen with usable artwork (animation enabled) | The currents decelerate and the overlap glow settles over about two seconds. The Renderer holds the resting frame and stops requesting continuous background frames. Playback resumes from that phase. |
| Platform reduced animation or Static Fixture Mode | The Now Playing Screen uses the static three-stop gradient. |
| Now Playing Screen without usable artwork | The static three-stop gradient uses the fixed navy, coral, and cream palette. |
| Status Screen | A static solid background fills the screen. |

Once Paused settles, the Renderer sleeps between other scheduled work such as
inactivity dimming and foreground pixel shift. Inactivity dimming applies
uniformly to the resting background. See the
[shader decision](../adr/0006-render-pigment-currents-in-the-fragment-shader.md)
for the rendering and scheduling tradeoff.

## Status Indicator

The Now Playing Screen uses a compact, circle-free Status Indicator. Every approved
symbol occupies the same fixed cell beside a bold uppercase label, so the
label begins at one stable position as playback changes. There is no border,
filled circle, glow, halo, or secondary detail. Status Screens use a
circular status treatment. Playing, Paused, Starting, and Idle use a play
triangle, pause bars, segmented ring with center point, and rounded square
silhouettes. Awaiting Roon Authorization uses interlocking chain links, Disconnected uses
crossed Wi-Fi arcs, and Output unavailable uses a speaker followed by an `X`.

Status Indicator contains only its symbol and label. Elapsed time,
held-time copy, preparation copy, and other secondary detail do not appear in
the status row; determinate time remains in the progress area.

Determinate progress remains a minimal linear track and fill without scrub,
transport, hover, or other control affordances. It spans the footer utility
width, with elapsed and remaining timing beneath it in tabular numerals so
updates do not shift their alignment. The played segment is heavier than the
remaining track, and the remaining track is vertically centered behind it.
Both use square ends with an abrupt square transition at the current position.
At 3840×2160, the played segment is approximately 12 px high, the remaining
track is approximately 6 px high, and the gap between progress or activity and
identities is approximately 40 px; these values scale responsively across peer
viewports.

During the existing five-second timing grace, show supported Estimated Timing
when it supplies determinate progress. Across Now Playing Screen replacements, retain
an existing rail even when incoming duration or position is unavailable, retract
its fill toward zero, and show only supported numerals. Never borrow the outgoing
duration. Supported incoming timing appears immediately if it arrives during
grace, and the fill travels to its supported fraction. Without an existing rail,
leave unsupported timing quiet.
Starting and Playing share this grace, so entering Playing does not restart it.
When playback begins after Idle in the same Tracked Zone, seed Estimated
Timing at zero if position is absent; expose it only when duration is known.
Initial subscription, reconnection, and Tracked Zone changes do not seed zero.
After grace expires, Playing without determinate timing uses the same footer
role for a compact activity treatment instead of fabricating a timeline.
Seven rounded vertical bars use symmetrical reference heights of
30%, 70%, 100%, 48%, 100%, 70%, and
30%, followed by `Audio active` and `Timing unavailable` on separate lines.
The waveform uses the current accent and the timing explanation uses muted
text. This treatment is independent of artwork availability: supplied artwork
remains present, while missing artwork uses the quiet field.

## Typography

Now Playing Screen typography is selected by role. Title uses bold, upright Sitka
Display with normal tracking when that family is installed on the host machine
and packaged Libre Baskerville otherwise. Artist and Album use normal
upright IBM Plex Sans, with semibold Artist and regular Album. Status
Indicator, progress and activity copy, timing, and identities also use packaged
IBM Plex Sans, independently of Title-face availability.

Now Playing Screen Status Indicator, timing, and identities request IBM Plex's
`wdth=96` variation through Pango. When the active face does not expose that
axis, Pango ignores the request and leaves the text at normal width; RoonScape
never applies synthetic geometric compression.

Status Screens atomically select Palatino Linotype with Segoe UI
when both host-provided families are available, and packaged Libre Baskerville
with IBM Plex Sans otherwise. Diagnostics uses the utility-family selection.
The packaged faces require neither a network request nor a global
installation. Every selected family remains the first member of a Pango
family stack so ordinary glyph fallback stays available for missing
characters.

## Motion and inactivity

Motion supports changing information, OLED Protection, and the artwork's
atmosphere through Pigment Currents. Determinate progress advances in place
while Playing and remains frozen between timing updates while Paused. During
continuous same-track Playing playback, when a non-decreasing reported position
arrives behind local projection within the 0.5-second seek tolerance, resolved
playback position converges smoothly forward onto the reported anchor rather
than snapping backward; genuine seeks and decreasing reported positions apply
immediately. Status and timing updates retain unchanged text and its position
in the current composition. Replacement text in the same space fades
out completely before its replacement fades in; determinate timing appears
immediately when available, then numeric progress advances in place.
A transition to a Status Screen retires outgoing text,
crossfades the background with text absent, then fades replacement text in.
Availability loss and disconnection retain that sequence. Now Playing
Transitions follow the coordinated reveal below; Status Indicator changes
and Lyrics Layout transitions retain their separate treatments.

Paused, Idle, and unavailable presentations dim to
`oledProtection.inactivityDimmedOpacity` after
`oledProtection.inactivityGracePeriodSeconds`. Playing and Starting remain at
full opacity.

Foreground pixel-shift starts at (0, 0) and follows a closed 120-step bowtie
through all four corners of the ±18 × ±12 physical-pixel envelope. Each step
advances at most one physical pixel per axis. The first glide starts one
`oledProtection.pixelShiftCadenceSeconds` interval after Renderer startup.
The default 20-second cadence gives a 40-minute lap.

In Live Mode the foreground glides for one second (or the cadence, if shorter)
with smoothstep easing, `t²(3 − 2t)`. Between glides it rests on integer physical
pixels. An otherwise settled Renderer wakes at the next tick, draws through
the glide, then sleeps. With reduced animation it snaps once per tick. Static
Fixture Mode holds (0, 0). The monotonic clock sets the phase through playback
changes, Now Playing Transitions, Layout Flips, inactivity dimming and changes
in Roon Availability. A clock jump takes effect on the next frame.

The artwork, border, shadow, print plate, and all
foreground sprites move together within the layout's existing clearance.
The background stays anchored to the viewport and fills it throughout each
foreground pixel shift.

The Renderer accumulates monotonic display time on the current Layout Flip
side, including Paused and Starting with content. Status Screens
pause the dwell clock, including when unavailable artwork
leaves too little content for the Now Playing Screen. Once that time reaches
`oledProtection.layoutFlipDwellSeconds` (900 seconds by default), the next
Now Playing Transition triggers a Layout Flip and resets the dwell. Compatible
same-track updates, artwork refreshes, seeks, and Lyrics Layout transitions
leave the current side in place. A `null` dwell disables Layout Flip. Status
Screens retain their centered layout, and Static Fixture Mode defaults
to `ArtworkLeft`.

The `OUTPUT · ZONE` identity row enters the Now Playing Screen fully visible, with the
timing slot raised. This starts a fresh 10-second hold on the first Now Playing Screen
after Renderer startup or on entry from a painted Status Screen,
including Idle and Starting without content. An unpainted Idle or Starting
between tracks preserves the row's visibility and the timing slot's position.
Brief outages also start a fresh hold, even when the Now Playing Screen returns before
the unavailable screen is painted.

At the end of the hold, the identity row fades out over 500 ms. The timing
slot then slides down over 500 ms with cubic ease-in-out until its bottom
occupies the raised optical baseline previously used by the identity row.
The entire slot moves in both the ordinary Now Playing Screen and the Lyrics
Layout. It carries the progress bar and elapsed and remaining timestamps,
or the indeterminate activity waveform and copy. Ordinary Title, Artist, and
Album keep their vertical positions and fitting. The Lyric Reel's lower clip
and bottom fade follow the progress bar top with the same lyric margin so
more upcoming cues can appear. The Primary Position and cue fitting stay fixed.

A live Tracked Output or Tracked Zone name change renews the hold. If the row is
hidden, the timing slot slides up over 500 ms with cubic ease-in-out, then the
identity row fades in over 500 ms. The 10-second hold begins once both names
are fully visible. A name change during hiding reverses the current fade or
slide from its current position. Timing movement and visible identity text
never overlap. Routine Now Playing Transitions with the same names, playback
state changes, seeks, and Lyrics Layout transitions preserve the identity
row and timing motion.

The Renderer schedules a wakeup at the end of the hold and requests continuous
frames for the footer only during a fade or slide. Reduced animation changes
directly between the raised visible and lowered hidden positions. Static
Fixture Mode keeps the identity row visible and the timing slot raised.
Status Screens keep their applicable identities visible, subject to
inactivity dimming.

Only the complete Starting ring rotates, using a 1.8-second linear revolution;
all other Status Indicator symbols remain static. The indeterminate
activity waveform is separate from Status Indicator and scales its bars
toward 28% on an approximately 1.1-second alternating ease-in-out cycle with
staggered phases. The platform's reduced-animation preference leaves Starting
and the waveform on stable, meaningful frames without removing the activity or
timing copy.

Animation advances with the display, with a 60 fps ceiling and no frame-rate
preference. At refresh rates up to 60 Hz, use every refresh. Above 60 Hz, update
every N refreshes, choosing the smallest integer N that keeps the cadence at or
below 60 fps: 120 Hz gives 60 fps, 144 Hz gives 48 fps, and 75 Hz gives 37.5 fps.
Preserve fractional refresh rates and stable spacing through timing-estimate
jitter. This applies to composition and content transitions, Lyric Reel motion,
Pigment Currents, foreground pixel-shift glides, determinate progress while
Playing, Starting, and the activity waveform.
Numeric time labels change only when their displayed values change. Inactivity
dimming is discrete. Static Fixture Mode shows settled transitions, fixed
progress, full opacity, and zero foreground offset. Reduced animation disables
animated transitions while keeping timing, progress, and pixel-shift live.

### Now Playing Transitions and content updates

A Now Playing Transition enters the Now Playing Screen from a Status Screen or
replaces a track. A Layout Flip fades the entire outgoing foreground
over 225 ms, including the artwork, print plate, unchanged metadata,
Status Indicator, progress rail, and any visible identity row. The layout
switches while the foreground is invisible. The incoming foreground reveals
over 225 ms as the outgoing and incoming backgrounds blend. `ArtworkRight`
mirrors the currents, gradient axis, and rail calming horizontally, keeping
each behind its corresponding content. Reduced animation applies the
incoming Layout Flip immediately.

For transitions that keep the same Layout Flip side, compare the displayed Title,
Artist, Album, Status Indicator, Output, and Zone independently against actual
incoming values. Retain unchanged text, identity labels, and separators through
the transition. The identity row shares its own visibility across tracks.
Missing incoming values clear the corresponding outgoing content.
Fade only changed text out over 225 ms, replace it while invisible, and reveal
it over 225 ms together with changed artwork and its background. The outgoing
and incoming backgrounds blend over that reveal using the same animation clock.
Fields changing together share these phases. Identical artwork remains
continuously visible.
Incoming timing and lyric motion remain live throughout the reveal. When the
Layout Flip side and lyric timeline stay the same, the Lyric Reel stays fully
visible through departure and reveal. If a compatible track's timeline is
briefly unavailable during a group change, the displayed reel stays visible
during lyric discovery grace and any in-flight Reel Lift finishes as playback
advances. Different lyric timelines fade during track replacement and when
lyric discovery supplies a different timeline.
On entry from a Status Screen, the identity row is visible from
the first Now Playing Screen frame, including on a Layout Flip. A replacement
that interrupts this entry fades the identity row from its visible opacity.
This early entry is an exception to the coordinated incoming reveal described in the
[layered compositing decision](../adr/0004-use-layered-compositing-for-now-playing-transitions.md).

Smoothly reposition retained text over the reveal when new wrapping, fitting, or
layout geometry changes its bounds. Move incoming text bounds with it so
fields remain separated throughout the reveal. Interpolate visible foreground colors
with the artwork palette, including during interrupted reveals, so retained
content never exposes an abrupt palette switch.

The Renderer presents received content with fallbacks and adds no wait for
missing content. The Bridge holds a pending Playback Snapshot during artwork
retrieval and publishes it with artwork on success or a fallback on failure.

Measure artwork reveal delay from the point when the Renderer has both artwork
data and its corresponding Playback Snapshot to the first displayed frame
that reveals the artwork:

- An artwork-only update reveals the artwork within 100 ms.
- A Now Playing Transition has a 225 ms outgoing-text departure and permits at
  most 100 ms of additional preparation delay before the coordinated reveal.
  Preparation may overlap departure; the incoming fade duration is separate.

When a track replaces another in the Lyrics Layout, inherit the artwork size
and metadata geometry visible at replacement. Clear the outgoing Lyric Reel
unless the same timeline stays visible on the same Layout Flip side.
Confirmed absence of synchronized lyrics, playback past the final Cue hold, or
a known long instrumental opening (more than eight seconds remaining before the
first nonblank Cue) starts the 580 ms transition to the ordinary Now Playing
Screen immediately, overlapping the 225 ms incoming reveal. When timed Cues are
known with eight seconds or less remaining before the first nonblank Cue, hold
the inherited Lyrics Layout (incoming artwork and compact Title/Artist masthead
with an empty lyric area) past the three-second discovery grace until
preparation starts three seconds before that Cue; entering the Lyrics Layout
from the ordinary Now Playing Screen still waits for that three-second
preparation lead. While the Lyric Feed observation is pending, show incoming
artwork and the compact Title/Artist masthead with an empty lyric area for up
to three monotonic seconds. A confirmed absence or known long instrumental
opening during this grace starts the exit immediately. Timed Cues select the
layout for the current playback position, including when they arrive after an
exit. Each new track gets its own lyric-discovery deadline, independent of the
five-second Estimated Timing grace. Pausing preserves the deadline.

During preparation, lyrics, progress, Status Indicator, and ongoing animations
continue normally. Superseded artwork must not make its first appearance after
a newer destination is selected.

Validate the preparation bound and physical-display cadence with newly arriving
artwork and interrupted transitions, including the ensuing fade.

When another destination arrives during a transition, use the latest
destination while preserving visual continuity. Replace an invisible
destination without restarting departure. Retarget an already visible
transition from its current appearance, retiring visible outgoing text before
revealing the latest destination's text, rather than completing an obsolete
presentation.

Compatible updates to the current track change only the affected content.
Crossfade artwork and its background together over 225 ms while text
remains visible. Apply the same independent field comparison, invisible
replacement, and smooth repositioning to partial metadata and identity updates.
Unchanged Status Indicator, timing, and lyrics remain visible and live.
Use the same latest-destination interruption behavior for partial updates. When animations
are disabled, apply the latest destination immediately.

### Continuous progress

Between Now Playing Screens, retain the progress rail and outgoing timing
through the 225 ms departure. At the coordinated artwork/background reveal,
switch elapsed and remaining numerals directly to supported incoming timing.
Animate only the fill toward the incoming fraction, or zero when no fraction is
supported; do not detour through zero when the incoming fraction is known.
Interpolate fill and rail colors with the palette over the full 225 ms reveal,
even when fill travel finishes earlier. Identical colors remain steady.

Fill travel uses easing over 225 ms multiplied by the absolute visual fraction
difference: half a rail takes 112.5 ms, and 80% to zero takes 180 ms. Zero distance
has no travel. Retarget interruptions from the currently visible fraction, and
rejoin the latest advancing playback fraction at completion. Ordinary timing
updates do not restart travel. A significant position discontinuity within a
continuing track travels in either direction by the same rule, accounting for
expected playback advancement with a 0.5-second tolerance. This includes paused
seeks and indistinguishable repeats; a seek alone does not fade content or
change the palette.

This motion changes only visual fill geometry. Reported Timing, Estimated
Timing, timing numerals, and lyrics remain independent and adopt new timing
immediately. Grace expiration and reset rules remain unchanged. Reduced animation
applies the latest fill destination immediately while timing stays live.
Status Screen transitions and diagnostics retain their existing behavior.

### Track continuity

The current Playback Snapshot contract has no stable track identifier.
Within a continuously available Tracked Zone, use the timing continuity rule
for presentation updates too: track metadata descriptions are compatible when no
Title, Artist, or Album value known on both sides conflicts. Missing values
are compatible; retain known values for subsequent continuity comparisons as
metadata arrives. Artwork changes alone do not establish a new track, and
playback state alone does not determine continuity.

A conflicting known metadata value is treated as a track change, even when it
may be a correction to the current track. Consecutive tracks with identical
metadata may be indistinguishable. Accept these limits rather than introduce
a second competing identity heuristic for presentation transitions; this rule
infers continuity and does not establish track identity.

## Status Screens

States without a useful artwork-and-metadata Now Playing Screen use the entire field
for a concise editorial message with a vertical accent bar. The grammar is
Status Indicator, then a heading with the viewer's takeaway or action, then
an explanation only when essential. Each heading and each present explanation
occupies one complete line across the supported landscape range.

| Condition                   | Status Indicator         | Heading                           | Explanation                                                                                     |
| --------------------------- | ------------------------ | --------------------------------- | ----------------------------------------------------------------------------------------------- |
| Idle                        | `IDLE`                   | `Nothing is playing`              | none                                                                                            |
| Starting without content    | `STARTING`               | `Preparing playback`              | none                                                                                            |
| Awaiting Roon Authorization | `AUTHORIZATION REQUIRED` | `Enable RoonScape`                | `In a Roon client, open Settings → Extensions and enable RoonScape.`                            |
| Disconnected                | `DISCONNECTED`           | `Waiting for Roon`                | `Check Roon Server and the network.`                                                            |
| Output unavailable          | `OUTPUT UNAVAILABLE`     | `Check the selected output`       | `Open RoonScape setup to choose another output, or make the selected output available in Roon.` |
| Playing without content     | `PLAYING`                | `Now Playing details unavailable` | none                                                                                            |
| Paused without content      | `PAUSED`                 | `Now Playing details unavailable` | none                                                                                            |

Available states show the Tracked Output and current Tracked Zone at one
stable bottom-right position, under the viewer-facing labels **Output** and
**Zone**. This is the Status Screen anchor; the Now Playing Screen places the row in its
raised unified footer. Output unavailable uses the same Status Screen anchor for
the persisted Tracked Output name alone, without a separator or Zone phrase,
because no current Tracked Zone is active. Awaiting Roon
Authorization and disconnected omit both identities because neither recovery
action depends on the configured output.

The accent bar and copy form a centered composition that occupies 60% of the
layout viewport. The accent is its stable left edge. Status Indicator, the
heading, and any explanation are left-aligned to one shared text edge after the
responsive accent inset. The composition remains independent of the
bottom-right identity row.

The heading occupies a fixed-height slot whose center is the viewport's
vertical midpoint. Status Indicator occupies one stable slot above it,
using the established responsive status-to-heading spacing. An optional
explanation occupies a fixed slot below the heading using the established
responsive heading-to-explanation spacing. The accent begins at the top of the
Status Indicator slot and ends after the heading slot when no explanation
is present. An explanation extends only the accent's bottom edge through its
slot; it does not move Status Indicator, the heading, or identities.

Each heading and explanation starts at its preferred responsive size and is
fitted independently after allocation. Only a line that would otherwise
ellipsize shrinks, choosing the largest size that completes the current
approved copy on one line. The fixed slots retain their preferred-typography
geometry while fitted glyphs remain centered within them, so copy length and
font fitting do not move any anchor. End ellipsis remains a defensive widget
fallback, but no approved Status Screen line is ellipsized. A change to approved
Status Screen copy requires renewed layout and visual fit review; this design does
not establish a permanent minimum font size for future copy.

Fixture Mode includes both Playing without content and Paused without content
so the shared content-unavailable behavior can be inspected in each active
playback condition.

Persistent product branding and unrelated controls are absent from the
viewer-facing presentation.
