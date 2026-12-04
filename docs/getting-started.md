# Getting Started

These steps assume you extracted the release into the stable `roonscape`
directory in your home directory.

## Complete first-time setup

From a terminal in your graphical session, start RoonScape:

```sh
cd ~/roonscape
./roonscape
```

RoonScape waits for Roon Authorization. In an official Roon client, open
**Settings → Extensions** and enable RoonScape. When the available outputs
appear in the terminal, use Up and Down to choose the Tracked Output that the
RoonScape Host should present, then press Enter.

At **Show synchronized lyrics (y/n):**, press Enter to accept the prefilled
`y`, or replace it with `n` to keep the ordinary artwork and metadata
presentation. When disabled, RoonScape does not open the optional Lyric Feed
connection; ordinary playback observation continues.

RoonScape next shows its OLED protection defaults. Press Enter to accept them,
or press C to customize all five settings. Enter durations in whole seconds and
dimmed opacity as a percentage. Enter `off` to save a disabled layout mirroring
preference. After saving the Display Configuration, RoonScape continues directly
into the presentation.

| `oledProtection` setting | Default |
| --- | --- |
| `inactivityGracePeriodSeconds` | 300 seconds before inactivity dimming |
| `inactivityDimmedOpacity` | `0.35` (35 percent) |
| `pixelShiftCadenceSeconds` | 60 seconds between foreground shifts in all live states |
| `layoutFlipDwellSeconds` | 900 seconds of dwell (`off` saves `null`) |
| `darkPaletteOnly` | `false` |

If the `oledProtection` block is omitted, RoonScape uses every default. The
Renderer dims during inactivity and shifts the foreground in all live states,
and loads the saved layout mirroring and dark-palette preferences.

## Change setup choices later

To change the Tracked Output, synchronized lyrics, or OLED protection choices,
open a terminal, return to the extracted release directory, and rerun setup:

```sh
cd ~/roonscape
./roonscape --setup
```

The prompts prefill your saved choices, including `y` or `n` for lyrics.
Complete the choices; Ctrl-C cancels without saving any changes. RoonScape saves
the updated Display Configuration and exits; start it normally when you are
ready to return to the presentation. Restart an already running RoonScape
session to apply the new choices; setup does not change it live.

## Inspect or set OLED protection from a source checkout

Run `npm run configure -- oled-protection` to see the effective settings. Set
all five by passing the grace period, dimmed opacity, pixel-shift cadence,
layout mirroring dwell, and dark-palette preference in that order:

```sh
npm run configure -- oled-protection
npm run configure -- oled-protection 240 0.3 45 1200 true
npm run configure -- oled-protection 240 0.3 45 off false
```

Use positive whole seconds for durations, a dimmed opacity greater than `0`
and less than `1`, and `true` or `false` for the dark-palette preference. The
command updates OLED protection for the existing Tracked Output and preserves
the other Display Configuration choices. Run setup first if no Tracked Output
is configured.

## Add an application-menu entry

After completing setup, run this from the extracted RoonScape directory:

```sh
./runtime/node/bin/node scripts/install-desktop.mjs
```

The entry launches the display without a terminal and supplies the RoonScape
icon to desktop environments that support it. It does not enable automatic
startup. If launch fails, run `./roonscape` in a terminal to see the error.

The entry, icon, and launch helper are installed for the current user under
`$XDG_DATA_HOME` (default `~/.local/share`). Keep the extracted directory in
place, or rerun the command after moving it. Remove the entry and icon with:

```sh
./runtime/node/bin/node scripts/install-desktop.mjs --uninstall
```

These commands require an archive containing the desktop integration files;
they are not available in older archives. For a source checkout, use the
[development instructions](development.md#desktop-launcher).

## Launch RoonScape when X starts

After first-time setup is complete, an X session that reads the owner's
`~/.xinitrc` can launch RoonScape. For an owner whose release is extracted at
`/home/roon/roonscape`, make this the final line of that file, replacing
`/home/roon` with the owner's actual absolute home-directory path:

```sh
exec /home/roon/roonscape/roonscape
```

This line launches RoonScape when that X session starts. It does not configure
tty login, automatic login, or starting X during boot.


## Collect Bridge diagnostics

For unattended debugging, add `--capture-bridge /path/to/bridge-capture` to a
Live Mode launch. Capture is off by default and retains up to 100 MiB of private
JSONL. `--capture-budget-mib INTEGER` selects a different total budget.
See [Bridge Diagnostic Capture](bridge-diagnostic-capture.md) for output,
redaction, artwork metadata, rotation, and best-effort failure behavior.
