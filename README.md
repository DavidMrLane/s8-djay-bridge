# s8-djay-bridge

Use the Traktor Kontrol S8 with djay Pro on macOS. Mix with the S8’s hardware controls and LED feedback, and see live waveforms, track details, and the djay library on its two built-in screens.

## Demo

[![Watch the Traktor Kontrol S8 and djay Pro bridge demo on YouTube](https://i.ytimg.com/vi/pS3GRXySgPM/hqdefault.jpg)](https://youtu.be/pS3GRXySgPM)

**Connection warning:** starting the bridge unloads the decks and/or changes djay's audio routing, including during passive connection. Start with empty decks and verify routing before a set. The app refuses to create the RANE endpoints if a matching SYSTEM ONE endpoint is already present.

## S5 and D2 hardware testers wanted

Have a **Traktor Kontrol S5** or **one or two Kontrol D2s** and run djay Pro on macOS? Support for these controllers is experimental. The automated tests pass, and we need reports from physical units.

Follow the MIDI mapping and build instructions below. If you have two D2s, plug both in before starting the bridge.

- **S5** — Check that both screens update. Try the Browse and Loop controls listed below, the transport and pads, and the mixer controls and button LEDs. Check that Remix opens the sampler and Shift + Remix opens Stems. Verify the mute and solo pads on each deck layer. Check that each channel meter follows its own deck while Cue and Filter LEDs stay in sync.
- **One D2** — Check that the screen, controls, and pad LEDs follow the selected deck as you cycle through A–D. Try scrubbing with the touchstrip on each deck.
- **Two D2s** — Check that the left unit controls A/C and the right unit controls B/D. Try switching decks, browsing, and loading on each side. Check that each touchstrip controls only its own deck. If the units come up swapped, try `S8_SWAP_D2_SIDES=1` and let us know.

Please report what works and what doesn’t. Include your controller setup, macOS and djay Pro versions, and the steps to reproduce any issues. Startup logs are helpful if a controller or screen doesn’t connect. [Report hardware test results](https://github.com/DavidMrLane/s8-djay-bridge/issues/new)

## Install the djay MIDI mapping

Double-click `profiles/Kontrol S8 Bridge.djayMidiMapping` in Finder to add it
to djay, or copy it into `~/Music/djay/MIDI Mappings/`. Then select
**Kontrol S8 Bridge** in djay Pro’s MIDI mapping settings. The bridge leaves
your existing mappings untouched.

The [included profile](profiles/Kontrol%20S8%20Bridge.djayMidiMapping) has
412 control entries and 28 explicit output entries, including assignments
repeated across decks.

## Build and run

Requires Rust and a macOS installation with CoreMIDI. Cargo fetches Encdr and Encdr Skia 0.9.19 from crates.io. Skia draws both 480×272 displays on one canvas.

```sh
cargo run --release --bin s8-djay-bridge
```

### Waveform display and timing

The bridge targets 60 frames per second by default. It smooths moving waveform peaks and keeps paused peaks sharp. Display smoothing leaves transport and cue positions unchanged.

For a 30 FPS comparison with controller input still running at 60 Hz, run `S8_DISPLAY_HZ=30 cargo run --release --locked --bin s8-djay-bridge`. The display target accepts 26–31 or 52–62 Hz. Other values fall back to 60.

On the S8, set `S8_FPS=1` to print submission rates and timing gaps every three seconds. These counters measure bridge activity, not the LCD refresh rate. For slow-motion video checks, set `S8_FRAME_MARKER=left`, `right` or `1` (both). Markers change queue behaviour and can increase USB traffic. Omit these variables for normal use.

### Optional S8 controller test

To reproduce the controller test, build the debug binary with
`cargo build --locked --bin s8-djay-bridge`, select the separate
`profiles/S8-Slider-Test.djayMidiMapping` in djay and run
`./Test-System-One.command`. This enables the CC71 rotary fallback and
saves a diagnostic log under `target/`. The test mapping omits the standard
mapping’s 16 stem solo assignments. Use the standard mapping and normal
launch command above for everyday use. Both modes support direct playlist selection.

### Optional GPU rendering on macOS

Install MoltenVK to let Encdr Skia render the S8 displays on the GPU. MoltenVK
runs Vulkan over Metal. [Homebrew MoltenVK formula](https://formulae.brew.sh/formula/molten-vk)

```sh
brew install molten-vk
cargo run --release --bin s8-djay-bridge
```

Encdr Skia finds MoltenVK automatically in the standard Homebrew locations.
Look for `Skia GPU acceleration initialized successfully via Vulkan` at startup.
If GPU initialization fails, the bridge falls back to CPU rendering.

### Experimental Kontrol S5 and D2 support

The bridge supports one Kontrol S8, one S5, or up to two D2s. Run it the same
way for all three and select the **Kontrol S8 Bridge** MIDI mapping in djay.
The S5 uses the project’s `descriptors/ni_kontrol_s5.json` override. The D2
uses Encdr’s built-in descriptor. Both still need physical testing with this bridge.

- **S5** uses both screens and the usual A/C and B/D deck layers. Turn Browse
  to navigate and press it to select. View toggles the browser. Turn Loop
  to change loop length in deck view and press it to toggle looping.
  In a track list, turn Loop to sort, press Settings while the sort menu
  is visible to reverse the order, or press the right performance mode
  button to preview. The left performance mode button selects Auto Loop pads.
  **Shift + Remix** opens Stems mode. Pads 1–4 toggle Vocal, Harmonic, Bass
  and Drums, and pads 5–8 solo those stems. **Remix** opens the sampler.
  Channel meters use djay’s VU feedback alongside the Cue and Filter LEDs.
- **D2** follows the selected djay deck on its own screen. With two D2s
  connected at startup, the left unit controls A/C and the right unit B/D.
  The Deck button toggles between the two decks on that unit. With one D2 it
  cycles A–D. If the units are assigned to the wrong sides, start the bridge
  with `S8_SWAP_D2_SIDES=1`. Set up audio output separately in djay.

### Experimental four-deck display telemetry

djay's SYSTEM ONE SysEx display feed supplies telemetry for decks A and B only.
The S8 can control all four djay decks, but the display data for C and D needs
a separate source. Enable the experimental PERFORMER LCD feed to try waveform,
tempo, and playhead telemetry on those decks.

```sh
S8_PERFORMER_DISPLAY=1 cargo run --release --bin s8-djay-bridge
```

PERFORMER sends detailed waveform tiles around the playhead. In testing, djay
has sometimes supplied no complete overview for C and D. In that case, the
bridge builds a partial overview from the tiles it receives, so sections can
remain blank until you play or seek through them.

The app initializes its MIDI ports before waiting for a connected controller. Its bundled S8 descriptor adds explicit report-ID routing and the four report-1 browse/loop encoders, based on the published S8 protocol documentation. Hardware facts from the Mixxx mapping and S8 protocol repositories are credited below; their GPL source code is not copied. The MIDI CC assignments remain a project profile that must be selected and matched in djay Pro.

### Library browsing

The S8 shows library information from djay Pro over the SYSTEM ONE protocol.
The highlight moves immediately as you turn the Browse knob.

- Hold **Shift** and turn **Browse** when sorting tracks by Title, Artist,
  Genre or Comment. Each click jumps to the first track of the next or
  previous initial in the displayed order. Numbers, symbols and blanks share
  a group. Genre and Comment use the local djay library when the title and
  artist identify an unambiguous value.
- When sorted by BPM, **Shift + Browse** jumps between whole BPM groups,
  skipping gaps. For example, 120.0 through 120.99 belong to the 120 group.
- When sorted by Key, **Shift + Browse** jumps by the full key, so 5d and
  5m are separate groups.

The destination letter, BPM or key appears briefly in the centre of the active
screen. Other sorts keep normal scrolling.

- Once the bridge has received every row in a list containing only playlists,
  it can tell djay to jump straight to the highlighted playlist, skipping the
  playlists in between.
- Other lists use relative scrolling, so the desktop selection may take a
  moment to catch up.
- An expanded folder can open automatically when you reach it. Press Back
  to collapse it.

**Known limitations**

In large folders and playlists, some rows may briefly appear blank while
the S8 waits for djay to send their contents.

## Features

### Deck controls

- **Four-deck layers.** In djay's four-deck view, the left Deck button switches between A and C, and the right switches between B and D. Each side's deck controls, pads, display, and deck LEDs follow the selected deck. Mixer strips and VU meters stay assigned to the physical A–D channels.
- **Transport.** Play/pause, Cue, BPM Sync, and Flux for Slip Mode. Shift + Play sends djay's scheduled play/pause action.
- **Loop and Move.** Press the Loop encoder to toggle auto-loop, turn it to halve or double the length, or hold Shift and turn it to beat-jump backward or forward.
- **Tempo and key.** Press the screen-side BPM or Key button, then turn Browse to adjust that value. In BPM mode, hold Shift for larger steps or press Browse to reset tempo.
- **Touch strips.** Swipe to nudge during playback or scrub with silent seeks while paused. Hold Shift before touching the strip to needle-drop to a position in the track. The strip LEDs show track position. Needle-drop accuracy at both ends of both strips is still listed for verification.

### Performance pads, stems, and effects

| S8 control | djay action |
| --- | --- |
| Hotcue | Set or jump to any of eight hotcues. Shift + tap schedules a cue jump. Shift + hold for about half a second deletes the cue. |
| Loop | Select an auto-loop of ¼, ½, 1, 2, 4, 8, 16, or 32 beats. |
| Freeze | Open djay's Looper (S8). The pads start and stop loops in djay's track colours, the four deck faders set that side's four track volumes with soft takeover, Browse picks the Looper pack, and pressing Freeze again moves through the three loop pages. Shift + Freeze triggers the eight slices in djay's Slicer mode. |
| Remix | Trigger eight sampler slots using djay's configured hold behavior. |
| Four deck faders and On buttons | Adjust and mute the selected deck's four Neural Mix stems. In Browse, On 1 reverses the sort direction while the sort menu is open, and On 4 toggles track preview. |
| FX Select and FX 1–4 | FX Select cycles the first effect; its LED is dim at rest and full while held. FX 1 resets all effects, and FX 2–4 toggle the three effect slots. |
| Four FX knobs | The first controls dry/wet for all three slots. The other three control the individual effect parameters. |

### Mixer and hardware feedback

- **Four mixer strips.** Channel volume, gain, high/mid/low EQ, filter amount, filter enable, and headphone cue on A–D. Shift + Filter cycles that channel's filter effect. The hardware crossfader controls djay's crossfader.
- **Software/direct-thru per channel.** Use the mixer deck-assign buttons to change modes. The bridge sets the djay channel volume to zero when switching to direct-thru and restores the last software fader level when switching back.
- **LED feedback.** Deck layers, Play, Cue, Sync, Flux, headphone cue, filters, effect slots, stem buttons, pad modes, hotcue colours, scheduled-cue flashing, loop length, and touch-strip position.
- **Channel VU ladders.** The profile and bridge route djay meter feedback to A–D and filter full-scale spikes during track loading. Hardware verification is recorded for A/B. The S8 drives its main output VU LEDs. [Hardware verification notes](TODO.md)

### Deck screens and library

- **Deck information.** Both 480 × 272 screens show artwork, title, artist, elapsed time and duration, musical key, BPM, tempo percentage, and track comments when available from the local djay library.
- **Waveforms.** Each deck view has a whole-track overview and a scrolling colour detail view with playhead, beat grid, hotcues, temporary cue, and active-loop shading as telemetry supplies them. Use the screen-side zoom buttons to choose a detail window of 3, 6, 12, 24, or 48 seconds. The default is 12 seconds. The original waveform is the default. Start the bridge with `--alternate-waveform` (`cargo run --release --bin s8-djay-bridge -- --alternate-waveform`) to begin with the alternate one. The button below the zoom buttons (bottom right of either screen) also switches both screens while the bridge runs, and that choice is remembered for starts without the option. Both use djay's section colours, on decks C/D too when the PERFORMER feed is on.
- **Independent Browse views.** Turn or press Browse to open the library on that side (with `--browse-touch` on the startup command, touching it is enough and the view closes by itself 3 to 4 seconds after release), or toggle it with the top-right screen button. Both sides can show the library at once. Scroll through folders and playlists, press Back to go up a level, and press Browse on a track to load it onto that side's selected deck. A successful load returns that screen to its deck view.
- **Library details, sorting, and preview.** See the current folder or playlist, highlighted row, artwork when available, track counts, and title, artist, BPM, and key. Sort ascending or descending by title, BPM, artist, key, rating, length, year, date added, genre, comment, or track number. Use the fourth screen encoder to scrub the preview.
- **Deck screen details.** Key and BPM tags (key coloured by the Camelot wheel), a blinking red countdown in the last 30 seconds, and the alternate waveform: the played part of the overview dimmed, the playhead 20 % left of centre, and djay's cue names on the detail waveform. With the four-deck feed, decks C/D also show their loop, hot cues, beat grid, and track title. See [docs/CHANGES.md](docs/CHANGES.md) for before/after screens.
- **Load protection.** The S8 warns before loading onto a playing deck. Pause the deck and retry to load the selected track.

### Bridge and display telemetry

- The bridge creates its virtual CoreMIDI ports on a dedicated MIDI thread before waiting for the S8. Hardware events reach that thread through a crossbeam channel.
- The version-specific SYSTEM ONE feed uses the `Rane SYSTEM ONE Port 2` endpoint identity. The bridge waits for djay's identification packet, sends one peer-identification keepalive, reassembles SysEx fragments, and decodes the protobuf fields used by the displays.
- Skia renders both screens at up to 60 FPS and skips frame submissions while frames are queued. The optional GPU setup and experimental C/D display feed are described above.

## Companion apps

- **[Looper Pack Maker](tools/looper-pack-maker)** replaces the loops of an installed djay Looper pack with your own, stretches them to the pack's tempo, renames them in djay's library so djay shows your names, and keeps a backup of the original pack and library. Build it with `tools/looper-pack-maker/make-app.sh`.

## Acknowledgements

Encdr provides the Kontrol S8 hardware support that this bridge builds on. It
handles device discovery, parses the S8's HID reports into control events, sends
LED updates, and delivers frames to both displays. Encdr Skia's
`SkiaDualScreenView` renders both screens on a shared canvas, with GPU
acceleration available on macOS through MoltenVK.

Thanks to RufusIbiza and the Encdr contributors for building and maintaining
this foundation, and for reviewing and incorporating the S8 improvements
contributed by this project. [Encdr on GitHub](https://github.com/RufusIbiza/Encdr)

Thanks to **kyleawayan**, whose SYSTEM ONE telemetry proof of concept
provided the missing piece that got this project off the ground. It showed
how to receive and decode djay Pro's display data, making it possible to
bring track information and waveforms to the S8. The bridge ports the
SYSTEM ONE endpoint identity, keepalive framing, SysEx fragment layout,
and protobuf field decoding from that work under its MIT license.
[SYSTEM ONE telemetry proof of concept](https://github.com/kyleawayan/djay-pro-bridge/tree/poc/system-one-telemetry) · [Third-party notices](THIRD_PARTY_NOTICES.md)

S8 input report and control facts were checked against [kontrol-s8-protocol](https://github.com/gusgustavodj/kontrol-s8-protocol) and [kontrol-s8-mixxx-mappings](https://github.com/gusgustavodj/kontrol-s8-mixxx-mappings). The channel VU report layout was verified on the S8. [Encdr S8 LED mapping notes](https://github.com/RufusIbiza/Encdr/blob/v0.9.18/s8_discovery/LED_MAPPING_STATUS.md)

Thanks to [varyform](https://github.com/varyform) for documenting and testing the S5 hardware layout in [kontrol-s5](https://github.com/varyform/kontrol-s5). We used that work to correct the bridge’s S5 control mappings and LED reports and to add channel VU meters.

The screen renderer places deck metadata beside artwork and draws separate overview and detailed waveforms with playback and beat-grid overlays. [SYSTEM ONE Inspector](https://github.com/kyleawayan/djay-pro-bridge/blob/poc/system-one-telemetry/Sources/SystemOneInspector/DashboardWindow.swift)

The library view shows the current library, highlighted selection, title, artist, BPM, key, and track counts using djay Pro telemetry. [Traktor Kontrol screen layout reference](https://github.com/ErikMinekus/traktor-kontrol-screens)
