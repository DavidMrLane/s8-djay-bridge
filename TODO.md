# S8 Bridge TODO

This list tracks remaining work for Codex on the Traktor Kontrol S8 and djay Pro bridge. The bridge uses Encdr 0.9.18 and `SkiaDualScreenView`. The SysEx VU architecture is deferred.

## Verified on the S8

- [x] Test the latest `Kontrol S8 Bridge.djayMidiMapping` in djay. Confirm play, cue, sync, pads, mixer controls, and the new headphone cue buttons use the bridge's CC messages.
- [x] Test headphone cue buttons A–D. Confirm each toggles the matching djay channel monitor cue and that its S8 LED follows the state.
- [x] Confirm channel A/B VU LEDs and screen meters stay clear when loading a stopped track and follow the audio during playback.
- [x] Test both Skia rendered screens on the S8. Check text visibility, overview and detailed waveforms, beat markers, cue placement, artwork, and side-specific browser behavior.

## Follow-up fixes

- [ ] Find a djay control for audible paused scrubbing and tune flick momentum. The jog MIDI mapping did not move the playhead, so paused scrubbing currently uses silent seeks.

- [x] Isolate the mixer VU startup report. Both channel ladders worked from a cold start with only the 33-byte HID feature report `F4 24 0F` (30 trailing zero bytes). Enabled by default in the bridge descriptor.
- [x] Confirm audio works normally with the isolated `F4 24 0F` startup report.

- [x] Complete the FX assignments.
- [x] Verify Browse scrolling and selection on the S8.
- [x] Verify beat jumps in both directions on Shift + Loop/Move.
- [x] Verify the Hotcue, Loop, Freeze, and Remix mode buttons select a pad mode.
- [x] Verify pad actions in each mode.
- [x] Check pad LED feedback in each mode.
- [x] Verify Flux toggles Slip Mode on the S8.
- [x] Verify touch strip nudging on the S8.
- [x] Fix the Shift + touch strip midpoint jump. The full 10-bit decoder improved needle drop on the S8, and the deck B trace confirmed zero on release.
- [ ] Verify needle-drop accuracy at both ends of both strips.
- [x] Confirm the S8 hardware drives the main output VU LEDs without a MIDI mapping.
- [x] Verify the Camelot key and active loop shading on both detailed waveforms.
- [ ] If VUs still peak while stopped, capture the incoming `Kontrol S8 Bridge` MIDI CC stream around a track load and play start. Compare meter CC 115/116 with play-state CC 0 and 1, then adjust the gate to match the observed djay output.
- [ ] If a headphone cue button or LED fails, log its S8 event name and returned MIDI CC, then correct the event or mapping entry without changing the confirmed A–D channel assignments.
- [x] Update `README.md` for Skia dual-screen rendering and MIDI CC mappings.
- [x] Remove unused bridge dependencies and fix the build warnings.

## Completed in the current implementation

- [x] Switch to `SkiaDualScreenView` and remove the WebView fallback.
- [x] Send button events as CC messages and handle CC feedback for transport, sync, mixer headphone cue controls, and A/B meter values.
- [x] Add mappings for the four S8 mixer headphone cue buttons and map their feedback to the controller LEDs.
- [x] Reset screen and hardware VU levels on track-title changes and filter full-scale load spikes until the playhead advances.
- [x] Keep mixer knobs and faders as Fader/Knob controls by omitting their `controlType`; map deck faders to stem levels.
