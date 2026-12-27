# S8 Bridge: changes on top of the original version

This document compares [s8-djay-bridge v0.2.0](https://github.com/DavidMrLane/s8-djay-bridge) (commit `4d4c2f2`) with these changes on top of it. They were first built and used daily on an earlier version with a **Traktor Kontrol S8** and **djay Pro 6.0.3** on a Mac Mini, then moved onto v0.2.0's structure. The S8-only features (Looper, FX Select LED) stay off on the S5 and D2.

The screen images are **not mock-ups**. They come from the bridge's own drawing code (`skia_screen`), built twice: once from v0.2.0 and once with these changes. Both builds draw the exact same test data (tracks, waveforms, cues, tempo).

---

## Summary

| Area | Before | After |
|---|---|---|
| Deck screen | Plain-text stats, playhead centered | Key and BPM in coloured tags, red countdown for the last 30 s, played part dimmed, playhead moved left, cue names |
| Decks C/D | No waveform or track data | Waveform, loop, beat grid, cues and track title |
| Browser | v0.2.0 navigation | Same navigation, plus blue folder icons, touch Browse to open, and a re-ask when "Opening list…" waits too long |
| Looper | Not available | Looper pad mode with its own screens, 3 pages, djay colours, faders with soft takeover |
| Looper packs | djay's packs only | Pack picker on the Browse knob, plus the **Looper Pack Maker** app for custom loops |
| Overlays | BPM and key only | Loop length when touching the Loop knob, even without telemetry |
| LEDs | FX Select dark | FX Select dim at rest, full while pressed |
| Tools | Terminal only | **S8 Panel** control app and `.command` scripts |

---

## 1. Deck screens

![Deck screens: before and after](img/deck_screens.png)

1. **Key and BPM tags.** The key tag takes its colour from the Camelot wheel and the BPM sits on a grey tag. The stats are pulled away from the right edge.
2. **Last 30 seconds.** The time turns into a blinking red countdown, like djay. The overview waveform blinks red too.
3. **Playhead 20 % left of centre** (`PLAYHEAD_FRACTION = 0.3`), so more of what is coming is visible. The waveform, grid, loops and cues all follow it.
4. **Cue names** (Intro, Build, Drop…) on the detail waveform.
5. **The played part of the overview is dimmed.**

![Deck stats close-up](img/stats_zoom_en.png)

### Decks C and D

SYSTEM ONE telemetry only covers decks A and B. For decks C and D, the bridge now reads the **PERFORMER LCD** feed and gets:

- the overview and detail waveforms;
- the engaged loop;
- hot cues with their colours;
- the beat grid, from djay's analysis files (`beatgrid.rs`);
- title and artist, from djay's play history (`deck_history.rs`), because that feed sends no title;
- cover art for tracks loaded in djay itself, read from the picture embedded in the audio file (MP3/AIFF/WAV ID3, M4A, FLAC) once the title is known (`cover_art.rs`).

---

## 2. Library browser

![Browser: before and after](img/browser_folders.png)

1. **Blue folder icon** before the current list's name.
2. **Blue folder icon** on every folder or playlist row, so it is clear where you are in the library.

**Touching the Browse knob** shows the library, as Traktor does. It closes 3 seconds after release unless the knob was turned or pressed.

Navigation keeps v0.2.0's own logic, including direct playlist selection and Shift + Browse jumps. One addition: when **"Opening list…"** waits more than 1.2 s, the bridge asks djay for the list again every 2 s and accepts the answer even if the new list has the same title and row count as the previous one. Before, that case could leave the screen waiting.

---

## 3. Looper (new)

**Freeze** switches the pads to Looper mode. **Shift + Freeze** opens the Slicer.

![Looper screen](img/looper_en.png)

- Each screen shows 4 tracks, each with a volume bar and its 6 loops, in djay's colours.
- **3 pages** with two loop rows each. The white band marks the rows the pads control.
- **Faders with soft takeover.** The white mark is the physical fader position while it has not yet caught up with the current volume, so the volume never jumps.
- For a pack replaced with Looper Pack Maker, each loop reads **"djay name: custom name"**.

![Pack picker](img/looper_picker_en.png)

In Looper mode, the **Browse** knob opens the pack picker. Pressing it loads the pack in djay.

---

## 4. Knob-touch overlays

![Loop and key overlays](img/overlays_en.png)

Touching the **Loop** knob shows the loop length, on decks C/D too. With no telemetry yet it shows "Loop —". Before, nothing appeared.

---

## 5. Looper Pack Maker (new app)

djay ignores new pack folders, but it plays the audio files inside a pack it already knows. The app uses that: it **replaces the loops of an existing pack** and keeps a backup of the original.

```mermaid
flowchart LR
    A[Custom loops<br/>WAV / MP3 / FLAC] --> B[Auto-placement<br/>by file name]
    B --> C{Tempo within<br/>2 % of the pack?}
    C -- no --> D[Flags 'X BPM off'<br/>and leaves it out]
    C -- yes --> E[Trims to 1, 2, 4, 8 or 16 bars<br/>FLAC 44.1 kHz 16-bit]
    E --> F[Backs up the original pack]
    F --> G[Installs over the djay pack]
    G --> H[Shown on the S8 as<br/>'djay: custom']
```

- 8 tracks × 6 loops grid with preview (Space or double-click).
- BPM is locked to the target pack (djay keeps each pack's tempo in its own database). Loops at another tempo are stretched to it, keeping their pitch; the tempo comes from the file's BPM tag, its name ("128bpm") or its length.
- Buttons to listen to the target pack, restore the original, delete custom packs, and export or import as ZIP.
- The target list also shows the rest of djay's Looper catalogue (read from djay's own cache), marked free or subscription, so you can see which packs to download in djay first.

---

## 6. S8 Panel (new app)

![S8 Panel](img/s8_panel.jpg)

A small control panel so the Terminal isn't needed (UI in Spanish):

- status lights for the bridge and djay;
- open djay with the bridge, or close the bridge;
- open or rebuild Looper Pack Maker;
- every `.command` script in the folder (new ones appear by themselves);
- view the browser log and open the bridge folder.

---

## 7. LEDs

| Button | Before | After |
|---|---|---|
| FX Select | Dark | Dim at rest, full while pressed |

---

## 8. Known limits

- **Effect names:** djay sends none over SYSTEM ONE or PERFORMER. The DDJ-GRV6 mapping output `beatFxDisplayIndex` was also tried, and djay does not update it when the effect changes.
- **New Looper packs:** djay only loads packs from its catalogue. That is why Looper Pack Maker replaces existing packs instead of creating new ones.
- **SYSTEM ONE telemetry:** covers decks A and B only. Decks C and D rely on the PERFORMER feed.

---

## 9. Files

| File | Change |
|---|---|
| `src/bridge/looper.rs` | new: Looper pads, faders with soft takeover, pack picker, Freeze page LED |
| `src/bridge/decks_cd.rs` | new: decks C/D title (PERFORMER row, djay history) and beat grid requests |
| `src/skia_screen/looper.rs` | new: Looper and pack picker screens, PERFORMER loop label |
| `src/skia_screen/deck.rs`, `waveform.rs`, `drawing.rs` | deck screen redesign, playhead, cue names, decks C/D loop/grid/cues |
| `src/skia_screen/browser.rs` | blue folder icons |
| `src/skia_screen.rs` | Looper state, list re-ask, loop overlay; drawing moved into `render()` so it can be tested without hardware |
| `src/bridge/input.rs`, `incoming.rs`, `feedback.rs`, `browser.rs`, `state.rs`, `pads.rs` | hooks for the above, Browse touch, FX Select LED |
| `src/controller.rs` | `PadMode::Looper` (S8: Freeze; Shift + Freeze keeps the Slicer) |
| `src/performer.rs` | decks C/D: loop, hot cues, beat grid, track info, browse rows, djay 6's 1000 ms tiles |
| `src/midi.rs`, `src/telemetry.rs` | Looper feedback, cue names |
| `src/beatgrid.rs`, `src/looper_pack.rs`, `src/deck_history.rs`, `src/cover_art.rs` | new: djay analysis grids, Looper packs, play history, embedded cover art |
| `profiles/Kontrol S8 Bridge.djayMidiMapping` | +56 controls and +56 outputs for djay's Looper (MIDI channel 5); nothing removed |
| `tools/looper-pack-maker/`, `tools/s8-panel/` | new companion apps |

All 80 tests pass, including new Looper and cover-art tests.

### How the screen images were made

`ScreenState::draw` now calls `render(&Canvas, first, count)`, so a frame can be drawn on a CPU surface without a controller connected. A local test filled the state with the same data in both builds and saved both screens (960 × 272).
