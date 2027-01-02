use super::*;
impl Bridge {
    pub(super) fn process_feedback(
        &mut self,
        state_rx: &crossbeam_channel::Receiver<midi::Feedback>,
        has_control: bool,
    ) {
        let device = self.devices[0];
        while let Ok(feedback) = state_rx.try_recv() {
            if self.looper_feedback(&feedback) {
                continue;
            }
            match feedback {
                midi::Feedback::LooperSample { .. } | midi::Feedback::LooperVolume { .. } => {}
                midi::Feedback::MixerFilter { channel, enabled } => {
                    // The S8 feature report selects active or idle, with the
                    // firmware supplying the dim idle brightness.
                    let value = if enabled {
                        LedValue::Bright
                    } else if self.controller == Controller::S5 {
                        LedValue::Dim
                    } else {
                        LedValue::Off
                    };
                    self.channels[channel].filter_leds = Some(value);
                    if has_control && self.channels[channel].software {
                        self.encdr
                            .reassert_led(device, MIXER_FILTERS[channel], value);
                    }
                }
                midi::Feedback::MixerCue { channel, enabled } => {
                    let previous = self.channels[channel].cue_enabled.replace(enabled);
                    let name = MIXER_CUES[channel];
                    if self.channels[channel].software {
                        self.encdr
                            .reassert_led(device, name, mixer_cue_led_value(enabled));
                    } else if enabled && previous != Some(true) {
                        turn_off_mixer_cue(&self.tx, name);
                    }
                }
                midi::Feedback::Led { deck, name, value } => {
                    let side = self.controller.deck_side(deck);
                    let visible = self.ui.active_decks[side] == deck;
                    if name == "play" {
                        tracing::debug!(target: "s8_play", deck, ?value, "Play light from djay");
                        self.decks[deck].playing = !matches!(value, LedValue::Off);
                        if deck >= 2 {
                            tracing::debug!(target: "s8_performer", deck = deck + 1, playing = self.decks[deck].playing, "Play feedback");
                        }
                        if visible && !self.decks[deck].playing {
                            self.ui.load_warnings[side] = false;
                        }
                    }
                    self.deck_leds[deck].insert(name, value);
                    let stem = ["on_1", "on_2", "on_3", "on_4"]
                        .iter()
                        .position(|&led| led == name);
                    if let Some(stem) = stem {
                        self.decks[deck].stem_leds[stem] = value;
                        if self.ui.browser_screens[side] {
                            continue;
                        }
                    }
                    if visible {
                        self.encdr.set_led_in_group(
                            self.devices[side],
                            self.controller.deck_led_group(side),
                            name,
                            value,
                        );
                    }
                }
                midi::Feedback::StemSolo {
                    deck,
                    stem,
                    enabled,
                } => {
                    self.decks[deck].stem_solo_leds[stem] = enabled;
                }
                midi::Feedback::HotCue { deck, pad, active } => {
                    let bit = 1 << pad;
                    if active {
                        self.decks[deck].hotcue_feedback |= bit;
                    } else {
                        self.decks[deck].hotcue_feedback &= !bit;
                    }
                    if !active {
                        self.decks[deck].scheduled_hot_cues[usize::from(pad)] = None;
                    }
                }
                midi::Feedback::ScheduledHotCue { deck, pad, active } => {
                    update_scheduled_cue_feedback(
                        &mut self.decks[deck].scheduled_hot_cues[pad],
                        active,
                    );
                }
                midi::Feedback::TrackLoaded { deck } => {
                    self.decks[deck].scheduled_hot_cues = [None; 8];
                    if deck >= 2 {
                        self.ui.performer_decks[deck].clear_overview();
                    }
                    self.cd_track_loaded(deck, self.pending_track_load[deck].is_some());
                    if let Some((track, cover)) = self.pending_track_load[deck].take() {
                        if !self.decks[deck].has_track_telemetry {
                            self.decks[deck].playing = false;
                            self.ui.deck_covers[deck] = cover;
                            self.ui.update_deck(
                                deck,
                                telemetry::DeckUpdate {
                                    deck: deck as u32,
                                    title: Some(track.title),
                                    artist: Some(track.artist),
                                    bpm: track.bpm,
                                    key: track.key,
                                    duration: track.duration,
                                    ..Default::default()
                                },
                            );
                        }
                        let side = self.controller.deck_side(deck);
                        if self.ui.active_decks[side] == deck {
                            self.ui.browser_screens[side] = false;
                            self.sides[side].browse_touch.loaded(std::time::Instant::now());
                            self.ui.load_warnings[side] = false;
                        }
                    }
                }
                midi::Feedback::TrackNamed { deck } => {
                    // Also when the track was already on the deck, where the title stays the same.
                    let side = self.controller.deck_side(deck.min(3));
                    if self.ui.active_decks[side] == deck
                        && self.loading_ab.is_some_and(|(loading, _)| loading == side)
                    {
                        self.loading_ab = None;
                        self.ui.browser_screens[side] = false;
                        self.ui.load_warnings[side] = false;
                        self.sides[side].browse_touch.loaded(std::time::Instant::now());
                    }
                }
                midi::Feedback::DeckProgress { deck, position } => {
                    if !self.decks[deck].has_track_telemetry && self.ui.decks[deck].title.is_some()
                    {
                        self.ui.decks[deck].position = Some(position);
                    }
                }
                midi::Feedback::Performer { deck, update } => {
                    self.cd_performer_info(deck, &update);
                    match &update {
                        performer::Update::Playhead { position_ms } => {
                            if self.ui.performer_decks[deck]
                                .playhead_ms
                                .is_some_and(|previous| previous.abs_diff(*position_ms) > 350)
                            {
                                self.decks[deck].scheduled_hot_cues = [None; 8];
                            }

                            if self.ui.performer_decks[deck]
                                .playhead_ms
                                .is_some_and(|previous| {
                                    (1..=250).contains(&previous.abs_diff(*position_ms))
                                })
                            {
                                self.decks[deck].performer_motion_at =
                                    Some(std::time::Instant::now());
                            }
                        }
                        performer::Update::ClearDetail => {
                            self.decks[deck].performer_motion_at = None
                        }
                        _ => {}
                    }
                    if let performer::Update::Palette(palette) = update {
                        if self.ui.performer_palette.as_ref() != Some(&palette) {
                            for display in &mut self.ui.performer_decks[2..] {
                                display.refresh_palette(&palette);
                            }
                            self.ui.performer_palette = Some(palette);
                        }
                    } else {
                        self.ui.performer_decks[deck].apply(
                            update,
                            self.ui.performer_palette.as_deref(),
                            self.ui.decks[deck].duration,
                        );
                    }
                }
                midi::Feedback::Deck(deck) => {
                    let index = deck.deck as usize;
                    if index >= self.ui.decks.len() {
                        continue;
                    }
                    let side = self.controller.deck_side(index);
                    let visible = self.ui.active_decks[side] == index;
                    for &cue in &self.ui.decks[index].cues {
                        if cue < 8 && !deck.cues.contains(&cue) {
                            self.decks[index].hotcue_feedback &= !(1 << cue);
                            self.decks[index].scheduled_hot_cues[cue as usize] = None;
                        }
                    }
                    // A deck snapshot can repeat the last velocity in unrelated
                    // updates. Only a playback transition supersedes Play feedback.
                    if index < 2
                        && let Some(playing) = playback_from_velocity(deck.velocity)
                        && Some(playing) != playback_from_velocity(self.ui.decks[index].velocity)
                    {
                        self.decks[index].playing = playing;
                        if visible && !playing {
                            self.ui.load_warnings[side] = false;
                            self.sides[side].retry_load_after_pause = false;
                        }
                    }
                    if let (Some(previous), Some(current), Some(duration)) =
                        (self.ui.decks[index].position, deck.position, deck.duration)
                    {
                        let advance = (current - previous) * duration;
                        if advance.abs() > 0.35 {
                            self.decks[index].scheduled_hot_cues = [None; 8];
                        }
                        if (0.002..=0.5).contains(&advance) {
                            self.decks[index].waiting_for_playback = false;
                        }
                    }
                    if let Some(title) = &deck.title {
                        self.decks[index].has_track_telemetry = true;
                        self.ui.deck_covers[index] = None;
                        if self.decks[index].title.as_ref() != Some(title) {
                            if visible {
                                self.sides[side].browse_touch.loaded(std::time::Instant::now());
                                self.ui.browser_screens[side] = false;
                                self.ui.load_warnings[side] = false;
                                self.ui.deck_adjustment[side] = None;
                            }
                            self.decks[index].scheduled_hot_cues = [None; 8];
                            self.decks[index].waiting_for_playback = true;
                            let meter_deck = index as u8;
                            update_mixer_vu_payload(&mut self.mixer_vu_payload, meter_deck, 0);
                            self.mixer_dirty = true;
                            self.decks[index].title = Some(title.clone());
                        }
                    }
                    self.ui.update_deck(index, deck);
                }
                midi::Feedback::Meter { deck, value } => {
                    let index = usize::from(deck);
                    if index >= self.ui.decks.len() {
                        continue;
                    }
                    if value != 0 && !self.channels[index].meter_seen {
                        eprintln!(
                            "Received nonzero djay VU feedback for deck {}: {value}",
                            index + 1
                        );
                        self.channels[index].meter_seen = true;
                    }
                    // The hardware ladder rounds values 122–127 to all 11 segments.
                    let raw_value = value;
                    let value = if self.decks[index].waiting_for_playback && value >= 122 {
                        0
                    } else {
                        value
                    };
                    if self.trace_channel_b && deck == 1 {
                        self.channel_b_peak = self.channel_b_peak.max(raw_value);
                        self.channel_b_samples += 1;
                        let state = (value, self.decks[index].waiting_for_playback, has_control);
                        let now = std::time::Instant::now();
                        if self
                            .last_channel_b_trace
                            .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(1))
                        {
                            eprintln!(
                                "Channel B VU: raw={raw_value}, peak={}, samples={}, filtered={}, waiting_for_playback={}, control={}",
                                self.channel_b_peak,
                                self.channel_b_samples,
                                state.0,
                                state.1,
                                state.2
                            );
                            self.last_channel_b_trace = Some(now);
                            self.channel_b_peak = 0;
                            self.channel_b_samples = 0;
                        }
                    }
                    update_mixer_vu_payload(&mut self.mixer_vu_payload, deck, value);
                    self.mixer_dirty = true;
                }
                midi::Feedback::Library(update) => {
                    if let Some(sort) = update.sort {
                        self.ui.browser_sort = sort;
                    }
                    if update
                        .title
                        .as_ref()
                        .is_some_and(|title| *title != self.ui.library.title)
                        || update
                            .row_count
                            .is_some_and(|count| Some(count) != self.ui.library.row_count)
                    {
                        self.last_library_viewport = None;
                        self.pending_folder_entry = None;
                    }
                    // Keep a queued click alive while djay is catching up, but
                    // don't extend the timeout for duplicate selection reports.
                    let previous = self.ui.library.selected;
                    let report_selection = update.selected.is_some() || update.title.is_some()
                        || update.row_count.is_some() || update.rows.iter().any(|row| row.id == 0);
                    self.ui.update_library(update);
                    if report_selection && self.ui.browser_screens.contains(&true) {
                        let library = &self.ui.library;
                        tracing::debug!(target: "s8_browse",
                            selected = ?library.selected, count = ?library.row_count,
                            first_kind = ?library.row(0).map(|row| row.kind.as_str()),
                            first_is_header = library.is_current_folder_header(0),
                            highlight = ?self.ui.browser_highlight(), "Library selection state");
                    }
                    if previous != self.ui.library.selected
                        && let Some((_, row, started)) = &mut self.pending_folder_entry
                        && self.ui.browser_highlight() == Some(*row)
                    {
                        *started = std::time::Instant::now();
                    }
                }
                midi::Feedback::Artwork { index, bytes } => {
                    self.ui.update_browser_artwork(index, &bytes);
                }
            }
        }

        for (deck, deleted) in self.deleted_hot_cues.into_iter().enumerate() {
            if deleted != 0 {
                self.decks[deck].hotcue_feedback &= !deleted;
                for (pad, pending) in self.decks[deck].scheduled_hot_cues.iter_mut().enumerate() {
                    if deleted & (1 << pad) != 0 {
                        *pending = None;
                    }
                }
            }
        }
    }
}
