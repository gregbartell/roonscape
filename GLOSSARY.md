# RoonScape

This context describes RoonScape: an unattended, read-only visual display of
current Roon playback (not a Roon Display, web controller, or remote) running on
a host machine with an attached display.

Keep terms alphabetized within each subsection of Language.

## Language

### Architecture and Roon

**Bridge**:
The part of RoonScape that observes Roon and supplies **Playback Snapshots** to
the **Renderer**. It is distinct from Roon's separate Roon Bridge application.
_Avoid_: Roon Bridge

**Configuration**:
RoonScape's persisted local settings, including the **Tracked Output**, lyrics
preference, and **OLED Protection**. It is stored separately from **Roon
Authorization** and does not alter Roon state.
_Avoid_: Roon settings

**Playback Snapshot**:
A complete point-in-time description of **Roon Availability**, playback state,
track details, timing, artwork, and lyrics supplied by the **Bridge** to the
**Renderer**.
_Avoid_: Event, update, renderer state

**Renderer**:
The native part of RoonScape that turns **Playback Snapshots** into the
viewer-facing display.
_Avoid_: Frontend, Roon Display

**Roon Authorization**:
Roon's persisted approval for RoonScape to connect as an extension. It is
independent of **Configuration**.
_Avoid_: Pairing, extension credentials

**Roon Availability**:
Whether RoonScape can currently observe the **Tracked Output** in Roon:
available, awaiting **Roon Authorization**, disconnected, or output unavailable.
It is separate from playback state.
_Avoid_: Playback state

**Tracked Output**:
The single physical Roon audio output saved in **Configuration** whose playback
RoonScape follows, even as it joins or leaves groups. It is not the host's video
output.
_Avoid_: Display Output, active zone, fallback zone

**Tracked Zone**:
The current Roon zone containing the **Tracked Output**, which changes when the
output is grouped or ungrouped.
_Avoid_: Display Zone, configured zone, fixed zone

### Screens and States

**Idle**:
The viewer-facing playback state used when an available **Tracked Output** has
no current playback, corresponding to Roon's stopped state.
_Avoid_: Stopped in viewer-facing copy

**Layout Flip**:
An **OLED Protection** mechanism that periodically swaps artwork and metadata
between the left and right sides of the **Now Playing Screen** to reduce uneven
panel wear.
_Avoid_: Layout mirroring, orientation swap

**Now Playing Screen**:
The primary viewer-facing screen showing current track artwork, progress, and
Roon's three display lines presented as track title, artist, and album (even
though Roon does not independently guarantee those semantics).
_Avoid_: Line 1, line 2, line 3, primary text, secondary text, tertiary text

**OLED Protection**:
Optional display-care behaviors configured locally to reduce burn-in risk,
covering inactivity dimming, foreground pixel shift, **Layout Flip**, and
dark-palette-only selection.
_Avoid_: Screen saver

**Starting**:
The viewer-facing playback state used while Roon reports that the **Tracked
Zone** is loading, whether or not track details are available yet.
_Avoid_: Loading, Preparing as a state name

**Status Indicator**:
The viewer-facing symbol and uppercase label identifying RoonScape's current
playback or **Roon Availability** state, such as Playing, Paused, Idle, or
Disconnected.
_Avoid_: Screen name, eyebrow

**Status Screen**:
A centered editorial screen shown when there is no usable **Now Playing
Screen**, displaying a **Status Indicator** with concise status or recovery
copy.
_Avoid_: Screen without artwork, no-art screen

### Lyrics

**Blank Cue**:
A timed empty **Cue** marking a pause in lyrics, distinct from missing lyrics.
_Avoid_: Missing lyric

**Cue**:
A timed lyric entry whose lines become active together. A cue may contain
multiple lines or be a **Blank Cue**.
_Avoid_: Line when referring to an entire cue

**Lyric Feed**:
An optional **Bridge** capability that observes synchronized lyric **Cues** for
the current **Tracked Zone** without controlling playback or activating a Roon
Web Display.
_Avoid_: Lyrics service, Web Display connection

**Lyric Reel**:
The vertical sequence of timed **Cues** shown around the active cue in the
**Lyrics Layout**, filling the available lyric area as space permits.

**Lyrics Layout**:
A layout of the **Now Playing Screen** in which timed lyrics take the central
role while artwork shrinks and track metadata compacts.
_Avoid_: Lyrics screen, karaoke mode

### Workflows and Diagnostics

**Bridge Capture**:
A retained, redacted chronology of decoded Roon messages received by the
**Bridge** and the resulting **Playback Snapshots**, used for debugging and
verification.
_Avoid_: Replay

**Fixture Mode**:
A development workflow in which RoonScape displays predefined **Fixture
Scenarios** without requiring a live Roon connection.
_Avoid_: Fixture version, test mode

**Fixture Scenario**:
A predefined **Playback Snapshot** sequence or state used for repeatable visual
inspection in **Fixture Mode**.
_Avoid_: Fixture screen, mode, screen

**Fixture Screenshot**:
A deterministic screenshot of a **Fixture Scenario** generated for repeatable
human review of the **Renderer**.
_Avoid_: Screen capture

**Live Mode**:
The normal RoonScape workflow in which the display reflects current state
observed from Roon.
_Avoid_: Live version, production mode
