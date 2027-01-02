# S8 Bridge: changes on top of the original version

This document compares [s8-djay-bridge v0.2.0](https://github.com/DavidMrLane/s8-djay-bridge) (commit `4d4c2f2`) with these changes on top of it. They were first built and used daily on an earlier version with a **Traktor Kontrol S8** and **djay Pro 6.0.3** on a Mac Mini, then moved onto v0.2.0's structure. The S8-only features (Looper, FX Select LED) stay off on the S5 and D2.

The screen images are **not mock-ups**. They come from the bridge's own drawing code (`skia_screen`), built twice: once from v0.2.0 and once with these changes. Both builds draw the exact same test data (tracks, waveforms, cues, tempo).

---

## Summary

| Area | Before | After |
|---|---|---|
| Deck screen | Plain-text stats, playhead centered | Key and BPM in coloured tags, red countdown for the last 30 s, played part dimmed, playhead moved left, cue names |
| Decks C/D | No waveform or track data | Waveform (whole track from the audio file when djay sends none), loop, beat grid, cues, title and cover art |
| Browser | v0.2.0 navigation | Same navigation, plus blue folder icons, optional touch on Browse to open (`--browse-touch`), and a re-ask when "Opening list…" waits too long |
| Looper | Not available | Looper pad mode with its own screens, 3 pages, djay colours, pack picture, faders with soft takeover |
| Looper packs | djay's packs only | Pack picker (with pictures) on the Browse knob, plus the **Looper Pack Maker** app: custom loops **with their own names in djay** |
| Overlays | BPM and key only | Loop length when touching the Loop knob, even without telemetry |
| LEDs | FX Select dark | FX Select dim at rest, full while pressed |

---

## 1. Deck screens

![Deck screens: before and after](img/deck_screens.png)

The bottom-right button of either screen switches both screens between the original v0.3.0 waveform (centred playhead, djay's section colours) and the alternate one. The original is the default and the last choice is remembered. `--alternate-waveform` on the startup command begins with the alternate one. Both keep djay's section colours. Points 3 to 5 and the blinking overview belong to the alternate waveform.

1. **Key and BPM tags.** The key tag takes its colour from the Camelot wheel and the BPM sits on a grey tag. The stats are pulled away from the right edge.
2. **Last 30 seconds.** The time turns into a blinking red countdown, like djay. The overview waveform blinks red too.
3. **Playhead 20 % left of centre** (`WaveformStyle::playhead_fraction`), so more of what is coming is visible. The waveform, grid, loops and cues all follow it.
4. **Cue names** (Intro, Build, Drop…) on the detail waveform.
5. **The played part of the overview is dimmed.**

![Deck stats close-up](img/stats_zoom_en.png)

### Decks C and D

SYSTEM ONE telemetry only covers decks A and B. For decks C and D, the bridge now reads the **PERFORMER LCD** feed and gets:

- the overview and detail waveforms. djay often sends C/D a blank or partial overview; the bridge then uses djay's analysis file if it can read it, or **decodes the track's audio file** and draws the whole overview as soon as the track loads (`file_waveform.rs`, under a second for a full track). Streamed tracks (Apple Music, Spotify) can't be read and keep filling in as they play;
- the engaged loop;
- hot cues with their colours;
- the beat grid, from djay's analysis files (`beatgrid.rs`). djay 6 now writes new analyses in a different, unreadable binary format (`DJMD`), so this works for tracks analysed before that change;
- title and artist, from djay's play history (`deck_history.rs`), because that feed sends no title;
- cover art for tracks loaded in djay itself, read from the picture embedded in the audio file (MP3/AIFF/WAV ID3, M4A, FLAC) once the title is known (`cover_art.rs`).

![Deck C with the whole-track overview from the audio file](img/deck_cd_overview.png)

**Section colours.** Decks C/D take djay's section colours from the overview it sends on the PERFORMER feed, for the whole overview and for the detail. Without it they use the hot cue colours, and only then a single deck colour.

**Colours on the S8.** The waveform keeps the blue in djay's pink (Chorus), which used to turn red, and its ambers are moved slightly towards orange because the S8 panel shows them yellower. Hot-cue pads on decks C/D take the colours of djay's cues instead of a fixed palette, and green, turquoise and pinkish red no longer fall on a neighbouring colour on any deck.

**This changes a djay setting.** djay sends deck D's colours to the `Rane PERFORMER LCD Right` port only if its preferences link that port to its PERFORMER LCD mapping, and it drops that link when the bridge reconnects. With the PERFORMER feed on, the bridge checks every 15 seconds and restores a missing link with `defaults` (`src/djay_lcd.rs`). It never replaces another choice, and it takes effect the next time djay opens.

---

## 2. Library browser

![Browser: before and after](img/browser_folders.png)

1. **Blue folder icon** before the current list's name.
2. **Blue folder icon** on every folder or playlist row, so it is clear where you are in the library.

**Touching the Browse knob** shows the library only with `--browse-touch` on the startup command; it is off by default. The view then closes 3 seconds after release, or 4 if the knob was turned or pressed. Loading a track returns to the deck, also when it is the track already on it.

**Long lists** are crossed with one `SetLibraryCurrentRow` next to the target plus one Up/Down step, because djay stops reporting the selection after a bare row change. While djay is behind, an amber band says what the bridge waits for. An empty list says so, and djay is answered again when it reopens while the bridge runs.

Navigation keeps v0.2.0's own logic, including direct playlist selection and Shift + Browse jumps. One addition: when **"Opening list…"** waits more than 1.2 s, the bridge asks djay for the list again every 2 s and accepts the answer even if the new list has the same title and row count as the previous one. Before, that case could leave the screen waiting.

---

## 3. Looper (new)

**Freeze** switches the pads to Looper mode. **Shift + Freeze** opens the Slicer. Entering the Looper leaves the pad mode of the track in djay alone.

![Looper screen](img/looper_en.png)

- Each screen shows 4 tracks, each with a volume bar and its 6 loops, in djay's colours.
- The header shows the **pack's picture** and its name; for a pack filled with Looper Pack Maker, your name first, then djay's ("Merengue Groove · EDM Vol. 1").
- **3 pages** with two loop rows each. A **white frame** in every column marks the two loops the pads control.
- **Faders with soft takeover.** The white mark is the physical fader position while it has not yet caught up with the current volume, so the volume never jumps.
- Loop names are the ones djay shows. Free pads read **"—"**.

![Pack picker](img/looper_picker_en.png)

In Looper mode, the **Browse** knob opens the pack picker, with each pack's picture. Pressing it loads the pack in djay.

---

## 4. Knob-touch overlays

![Loop and key overlays](img/overlays_en.png)

Touching the **Loop** knob shows the loop length, on decks C/D too. With no telemetry yet it shows "Loop —". Before, nothing appeared.

---

## 5. Looper Pack Maker (new app)

![Looper Pack Maker](img/looper_pack_maker.png)

djay ignores new pack folders, but it plays the audio files inside a pack it already knows. The app uses that: it **replaces the loops of an existing pack** and keeps a backup of the original.

```mermaid
flowchart LR
    A[Custom loops<br/>WAV / MP3 / FLAC] --> B[Auto-placement<br/>by file name]
    B --> C[Rename them<br/>if you like]
    C --> D[Stretch to the pack tempo<br/>pitch kept]
    D --> E[FLAC 44.1 kHz 16-bit<br/>1 to 16 bars]
    E --> F[Back up the pack<br/>and djay's library]
    F --> G[Install over the djay pack<br/>and rename the loops in djay]
    G --> H[djay and the S8<br/>show your names]
```

- 8 tracks × 6 loops grid with preview (Space or double-click). Hover a loop to remove it; select it to **rename** it.
- BPM is locked to the target pack. Loops at another tempo are **stretched** to it (WSOLA, pitch kept); the tempo comes from the file's BPM tag, its name ("128bpm") or its length.
- **Your loop names in djay.** djay takes each loop's name from its library database (`MediaLibrary.db`, a YapDatabase), not from the pack's `index.json`. **Install in djay** closes djay, backs up the database, renames the pack's loop records and reopens djay (`djaydb.rs`). The records are "TSAF" blobs in which the bpm value after `contentPackUUID` must start at a 4-byte boundary, so the zero padding before it is redone for each new name; without it djay drops the loop. **Restore** puts djay's names back.
- Free pads play one silent bar and show "—".
- Your own picture for the pack, shown in djay and on the S8.
- Buttons to listen to the target pack, restore the original, delete custom packs, and export or import as ZIP.
- The target list also shows the rest of djay's Looper catalogue (read from djay's own cache), so you can see which packs to download in djay first.

---

## 6. LEDs

| Button | Before | After |
|---|---|---|
| FX Select | Dark | Dim at rest, full while pressed |

---

## 7. Known limits

- **Effect names:** djay sends none over SYSTEM ONE or PERFORMER. The DDJ-GRV6 mapping output `beatFxDisplayIndex` was also tried, and djay does not update it when the effect changes.
- **New Looper packs:** djay only loads packs from its catalogue. That is why Looper Pack Maker replaces existing packs instead of creating new ones.
- **SYSTEM ONE telemetry:** covers decks A and B only. Decks C and D rely on the PERFORMER feed.
- **djay alerts:** djay sends nothing over SYSTEM ONE or PERFORMER when it shows an alert (checked against the macOS log at the moment an alert opened), so they can't be shown on the S8 from MIDI.
- **djay 6 analysis files:** new analyses use an unreadable binary format (`DJMD`), so beat grids for C/D come only from older analyses, and the C/D overview falls back to the audio file.
- **Looper pack names:** only the loop names are renamed in djay; the pack's own record is more complex and is left untouched.
- **Starting the bridge** can unload decks or change djay's audio routing, as v0.2.0's README warns.

---

## 8. Files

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
| `src/beatgrid.rs`, `src/looper_pack.rs`, `src/deck_history.rs`, `src/cover_art.rs` | new: djay analysis grids and overviews, Looper packs and pictures, play history, embedded cover art |
| `src/file_waveform.rs` | new: decks C/D whole-track overview decoded from the audio file (symphonia) |
| `profiles/Kontrol S8 Bridge.djayMidiMapping` | +56 controls and +56 outputs for djay's Looper (MIDI channel 5); nothing removed |
| `tools/looper-pack-maker/` | new companion app; `src/djaydb.rs` renames loops in djay's library |

All 105 bridge tests and 12 Looper Pack Maker tests pass, including tests for the djay record padding against real djay records.

### How the screen images were made

`ScreenState::draw` now calls `render(&Canvas, first, count)`, so a frame can be drawn on a CPU surface without a controller connected. A local test filled the state with the same data in both builds and saved both screens (960 × 272).
