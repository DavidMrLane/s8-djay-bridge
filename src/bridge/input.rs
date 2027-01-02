use super::*;
impl Bridge {
    pub(super) fn process_input(
        &mut self,
        events: &crossbeam_channel::Receiver<Event>,
        side_control: [bool; 2],
    ) {
        let screen_count = self.controller.screen_count();
        while let Ok(event) = events.try_recv() {
            let device = event.device_id();
            let Some(side) = self.devices[..screen_count]
                .iter()
                .position(|&id| id == device)
            else {
                continue;
            };
            let has_control = side_control[side];
            // Reconcile Shift from its report byte if encdr missed the button
            // edge. Other controls share the byte, so mask off their bits.
            let event = match event {
                Event::Slider {
                    device,
                    name,
                    value,
                } if matches!(name, "left_shift_report" | "right_shift_report") => {
                    let side = usize::from(name == "right_shift_report");
                    let pressed = value as u8 & 0x80 != 0;
                    tracing::trace!(target: "s8_bpm", side = side + 1, pressed, raw = value as u8, "S8 Shift report");
                    if self.sides[side].shift == pressed {
                        continue;
                    }
                    let name = if side == 0 {
                        "left_shift"
                    } else {
                        "right_shift"
                    };
                    Event::Button {
                        device,
                        name,
                        pressed,
                    }
                }
                event => event,
            };
            match event {
                Event::Slider { name, value, .. } => self.slider(side, name, value),
                Event::Touch { name, touched, .. } => self.touch(side, name, touched),
                Event::Button { name, pressed, .. } => {
                    self.button(device, has_control, side, name, pressed)
                }
                Event::Encoder { name, delta, .. } => self.encoder(side, name, delta),
                Event::EncoderFine { name, delta, .. } => self.fine_encoder(side, name, delta),
                _ => {}
            }
        }
    }
    fn slider(&mut self, side: usize, name: &'static str, value: f32) {
        let name = self.controller.input_name(name, side);
        if mixer_channel_index(name, "mixer_")
            .is_some_and(|channel| !self.channels[channel].software)
        {
            return;
        }
        if let Some(channel) = MIXER_FADERS.iter().position(|&fader| fader == name) {
            self.channels[channel].software_fader_levels = Some(value);
        }
        let strip = match name {
            "left_touchstrip" => Some(0),
            "right_touchstrip" => Some(1),
            _ => None,
        };
        if let Some(index) = strip {
            let strip = &mut self.sides[index].strip;
            let position = TouchStrip::decode_position(value);
            let touched = position != 0;
            if strip.touched != touched {
                if self.trace_needle_drop && (self.sides[index].shift || strip.needle_drop) {
                    eprintln!("S8 needle drop touch: deck={} touched={touched}", index + 1);
                }
                // Flush the last scrub sample before discarding the idle reading.
                if !touched
                    && strip.scrub_origin.is_some()
                    && let Some(message) = strip.midi_message(
                        self.ui.active_decks[index] as u8,
                        &self.ui.decks[self.ui.active_decks[index]],
                    )
                {
                    let _ = self.tx.send(message);
                }
                strip.touched = touched;
                strip.previous = None;
                strip.scrub_origin = None;
                strip.needle_drop = touched && self.sides[index].shift;
            }
            strip.position = position;
            if self.trace_needle_drop && self.sides[index].shift {
                eprintln!(
                    "S8 strip sample: deck={} raw=0x{position:03x} touched={touched}",
                    index + 1
                );
            }
            if strip.touched
                && !strip.needle_drop
                && strip.previous.is_none()
                && self.ui.decks[self.ui.active_decks[index]].velocity == Some(0.0)
            {
                if let Some(message) = strip.midi_message(
                    self.ui.active_decks[index] as u8,
                    &self.ui.decks[self.ui.active_decks[index]],
                ) {
                    let _ = self.tx.send(message);
                }
            }
        } else if self.controller == Controller::S8 && self.looper_slider(name, value) {
        } else if let Some(mut message) = mapping::slider_message(&name, value) {
            if self.controller == Controller::S5 && name == "crossfader" {
                message[2] = (value.clamp(0.0, 1.0) * 127.0).round() as u8;
            }
            if name.starts_with("left_") || name.starts_with("right_") {
                let active = self.ui.active_decks[usize::from(message[0] & 1)] as u8;
                message[0] = 0xb0 | active;
                if self.controller == Controller::D2
                    && name.starts_with("left_fader_")
                    && active % 2 == 1
                {
                    message[1] += 4;
                }
            }
            if self.trace_crossfader
                && name == "crossfader"
                && self.last_crossfader_cc != Some(message[2])
            {
                eprintln!(
                    "S8 crossfader: raw={value:.0} MIDI CC {}={}",
                    message[1], message[2]
                );
                self.last_crossfader_cc = Some(message[2]);
            }
            if matches!(name, "left_fx_dial_1" | "right_fx_dial_1") {
                // Each djay effect slot gets its own absolute Dry/Wet CC.
                for cc in [117, 118] {
                    let _ = self.tx.send(vec![message[0], cc, message[2]]);
                }
            }
            let _ = self.tx.send(message);
        }
    }
    fn touch(&mut self, side: usize, name: &'static str, touched: bool) {
        match self.controller.input_name(name, side) {
            "left_loop_touch" => self.sides[0].loop_touched = touched,
            "right_loop_touch" => self.sides[1].loop_touched = touched,
            name @ ("left_browse_touch" | "right_browse_touch") => {
                let side = usize::from(name == "right_browse_touch");
                let now = std::time::Instant::now();
                if touched {
                    let can_open = self.touch_opens_browser
                        && !self.ui.browser_screens[side]
                        && self.decks[self.ui.active_decks[side]].pad_mode != PadMode::Looper
                        && self.ui.deck_adjustment[side].is_none();
                    if self.sides[side].browse_touch.touch(can_open, now) {
                        self.ui.browser_screens[side] = true;
                    }
                } else {
                    self.sides[side].browse_touch.release(now);
                }
            }
            name @ ("left_screen_encoder_touch_1" | "right_screen_encoder_touch_1") => {
                let side = usize::from(name == "right_screen_encoder_touch_1");
                self.sides[side].sort_knob_touched = touched;
                if self.ui.browser_screens[side] && self.ui.has_track_list() {
                    self.sides[side].sort_menu_until =
                        Some(std::time::Instant::now() + Duration::from_millis(1000));
                    self.ui.browser_sort_menu[side] = true;
                }
            }
            _ => {}
        }
    }
    fn button(
        &mut self,
        device: encdr::DeviceId,
        has_control: bool,
        side: usize,
        name: &'static str,
        pressed: bool,
    ) {
        let name = self.controller.input_name(name, side);
        // FX Select has no state in djay: dim at rest, full while held.
        if has_control
            && self.controller == Controller::S8
            && let Some(fx_side) = match name {
                "left_fx_select" => Some(0),
                "right_fx_select" => Some(1),
                _ => None,
            }
        {
            let value = if pressed {
                LedValue::Bright
            } else {
                LedValue::Dim
            };
            self.encdr.set_led_in_group(
                device,
                self.controller.deck_led_group(fx_side),
                "fx_select",
                value,
            );
        }
        let name = match name {
            "left_screen_left_1"
                if self.controller == Controller::S5 && self.ui.browser_screens[0] =>
            {
                "left_on_1"
            }
            "right_screen_left_1"
                if self.controller == Controller::S5 && self.ui.browser_screens[1] =>
            {
                "right_on_1"
            }
            "left_screen_right_4"
                if self.controller == Controller::S5 && self.ui.browser_screens[0] =>
            {
                "left_on_4"
            }
            "right_screen_right_4"
                if self.controller == Controller::S5 && self.ui.browser_screens[1] =>
            {
                "right_on_4"
            }
            _ => name,
        };
        if let Some((side, selected)) =
            self.controller
                .deck_selection(name, self.ui.active_decks, side)
        {
            if pressed && self.ui.active_decks[side] != selected {
                self.ui.active_decks[side] = selected;
                self.sides[side].displayed_pads = None;
                let active = self.ui.active_decks[side];
                self.ui.browser_screens[side] = false;
                self.ui.load_warnings[side] = false;
                self.ui.deck_adjustment[side] = None;
                self.sides[side].retry_load_after_pause = false;
                self.sides[side].loop_adjusted_at = None;
                self.sides[side].loop_led_steps = None;
                self.sides[side].strip = TouchStrip::default();
                self.sides[side].touchstrip_led_positions = None;
                self.sides[side].browser_exit_leds = None;
                if has_control {
                    let group = self.controller.deck_led_group(side);
                    update_deck_layer_led(&self.encdr, device, self.controller, side, active);
                    for name in [
                        "play",
                        "cue",
                        "sync_green",
                        "flux",
                        "fx_select",
                        "fx_2",
                        "fx_3",
                        "fx_4",
                    ] {
                        let default = if name.starts_with("fx_") {
                            LedValue::Dim
                        } else {
                            LedValue::Off
                        };
                        self.encdr.set_led_in_group(
                            device,
                            group,
                            name,
                            self.deck_leds[active].get(name).copied().unwrap_or(default),
                        );
                    }
                    update_pad_mode_leds(&self.encdr, device, group, self.decks[active].pad_mode);
                }
            }
            return;
        }
        if !pressed && let Some((cc, side, started)) = self.shifted_hot_cues.remove(name) {
            if let Some(started) = started {
                if started.elapsed() < HOT_CUE_HOLD {
                    send_hot_cue_action(&self.tx, cc);
                    let index = usize::from(cc - 48);
                    let pending = &mut self.decks[index / 8].scheduled_hot_cues[index % 8];
                    *pending = pending.is_none().then(std::time::Instant::now);
                } else if self.sides[side].shift {
                    send_hot_cue_action(&self.tx, cc + 32);
                    let pad = cc - 48;
                    self.deleted_hot_cues[usize::from(pad / 8)] |= 1 << (pad % 8);
                }
            }
            return;
        }
        if !pressed && let Some(message) = self.held_deck_buttons.release(name) {
            if message[1] == 122 {
                self.sides[usize::from(name.starts_with("right_"))].browse_press_cc = None;
            }
            let _ = self.tx.send(message);
            return;
        }
        let back = match name {
            "left_back" | "left_screen_right_1" => Some(0),
            "right_back" | "right_screen_right_1" => Some(1),
            _ => None,
        };
        if let Some(deck) = back {
            if pressed {
                self.sides[deck].retry_load_after_pause = false;
            }
            if pressed && self.ui.load_warnings[deck] {
                self.ui.load_warnings[deck] = false;
                self.sides[deck].dismissed_load_warning = true;
                return;
            }
            if !pressed && std::mem::take(&mut self.sides[deck].dismissed_load_warning) {
                return;
            }
        }
        if self.mixer_button(device, has_control, name, pressed) {
            return;
        }
        let shift_button = match name {
            "left_shift" => Some((0, self.controller.deck_led_group(0))),
            "right_shift" => Some((1, self.controller.deck_led_group(1))),
            _ => None,
        };
        if let Some((index, group)) = shift_button {
            tracing::debug!(target: "s8_bpm", side = index + 1, pressed, "S8 Shift event");
            if self.sides[index].shift && !pressed {
                // Finish the detent already in flight. Discard any
                // other coarse detents so fine adjustment can resume.
                self.sides[index].bpm_steps = self.sides[index]
                    .bpm_steps
                    .map(|(deck, note, count)| (deck, note, count % 10))
                    .filter(|&(_, _, count)| count != 0);
            }
            self.sides[index].shift = pressed;
            if has_control {
                self.encdr.set_led_in_group(
                    device,
                    group,
                    "shift",
                    if pressed {
                        LedValue::Bright
                    } else {
                        LedValue::Dim
                    },
                );
            }
        }
        if pressed {
            match name {
                "left_screen_right_1" => {
                    self.ui.browser_screens[0] = !self.ui.browser_screens[0];
                    self.ui.deck_adjustment[0] = None;
                }
                "right_screen_right_1" => {
                    self.ui.browser_screens[1] = !self.ui.browser_screens[1];
                    self.ui.deck_adjustment[1] = None;
                }
                "left_screen_left_2" => self
                    .ui
                    .toggle_adjustment(0, skia_screen::DeckAdjustment::Bpm),
                "left_screen_left_3" => self
                    .ui
                    .toggle_adjustment(0, skia_screen::DeckAdjustment::Key),
                "right_screen_left_2" => self
                    .ui
                    .toggle_adjustment(1, skia_screen::DeckAdjustment::Bpm),
                "right_screen_left_3" => self
                    .ui
                    .toggle_adjustment(1, skia_screen::DeckAdjustment::Key),
                "left_screen_right_2" if !self.ui.browser_screens[0] => {
                    self.ui.adjust_detail_zoom(0, -1)
                }
                "left_screen_right_3" if !self.ui.browser_screens[0] => {
                    self.ui.adjust_detail_zoom(0, 1)
                }
                "right_screen_right_2" if !self.ui.browser_screens[1] => {
                    self.ui.adjust_detail_zoom(1, -1)
                }
                "right_screen_right_3" if !self.ui.browser_screens[1] => {
                    self.ui.adjust_detail_zoom(1, 1)
                }
                "left_screen_right_4" if self.showing_deck(0) => self.switch_waveform_style(),
                "right_screen_right_4" if self.showing_deck(1) => self.switch_waveform_style(),
                _ => {}
            }
        }
        self.mapped_button(device, has_control, name, pressed);
    }
    fn showing_deck(&self, side: usize) -> bool {
        !self.ui.browser_screens[side] && self.ui.looper_screens[side].is_none()
    }
    fn switch_waveform_style(&mut self) {
        self.ui.waveform_style = self.ui.waveform_style.toggled();
        crate::settings::save_waveform_style(self.ui.waveform_style);
    }
    fn mapped_button(
        &mut self,
        device: encdr::DeviceId,
        has_control: bool,
        name: &'static str,
        pressed: bool,
    ) {
        if let Some(mut message) = mapping::button_message(&name, pressed) {
            let deck = usize::from(message[0] & 0x0f);
            if message[1] == 0 {
                tracing::debug!(
                    target: "s8_play",
                    side = deck,
                    pressed,
                    shift = self.sides[deck].shift,
                    active = self.ui.active_decks[deck],
                    playing = self.decks[self.ui.active_decks[deck]].playing,
                    ?message,
                    "Play button"
                );
            }
            if message[1] == 0 && pressed && self.sides[deck].shift {
                let active = self.ui.active_decks[deck] as u8;
                let scheduled_play = vec![0xbf, 40 + active, 127];
                self.held_deck_buttons.press(name, &scheduled_play);
                let _ = self.tx.send(scheduled_play);
                return;
            }
            if message[1] == 3 && self.ui.browser_screens[deck] {
                if pressed {
                    self.pending_folder_entry = None;
                    self.ui.await_library_navigation(false);
                    self.last_library_viewport = None;
                    let _ = self.tx.send(telemetry::library_change_level(false));
                }
                return;
            }
            match message[1] {
                0 if pressed && deck < self.ui.load_warnings.len() => {
                    let active = self.ui.active_decks[deck];
                    // Remember a pause even if no warning was open yet.
                    let was_playing = !self.sides[deck].retry_load_after_pause
                        && (self.ui.load_warnings[deck]
                            || browse_deck_playing(
                                self.decks[active].playing,
                                self.ui.decks[active].velocity,
                                self.ui.performer_decks[active].playhead_ms.is_some(),
                                self.decks[active].performer_motion_at,
                            ));
                    self.sides[deck].retry_load_after_pause = was_playing;
                    self.ui.load_warnings[deck] = false;
                    if active >= 2 && self.ui.decks[active].title.is_some() {
                        self.decks[active].playing = !was_playing;
                    }
                }
                1 if pressed
                    && self.ui.active_decks[deck] >= 2
                    && self.decks[self.ui.active_decks[deck]].playing =>
                {
                    self.decks[self.ui.active_decks[deck]].playing = false;
                }
                cc @ 64..=67 if self.ui.browser_screens[deck] => {
                    if pressed && cc == 64 && self.ui.browser_sort_menu[deck] {
                        self.ui.browser_sort.ascending = !self.ui.browser_sort.ascending;
                        self.sides[deck].sort_menu_until =
                            Some(std::time::Instant::now() + Duration::from_secs(1));
                        self.apply_browser_sort();
                    } else if pressed && cc == 67 {
                        let _ = self.tx.send(vec![message[0], 69, 127]);
                        let _ = self.tx.send(vec![message[0], 69, 0]);
                    }
                    return;
                }
                121 if self.looper_browse_press(deck, pressed) => return,
                121 => {
                    self.sides[deck].browse_touch.keep_open(std::time::Instant::now());
                    if pressed {
                        tracing::debug!(
                            target: "s8_browse",
                            deck = self.ui.active_decks[deck] + 1,
                            selected = ?self.ui.library.selected,
                            kind = ?self.ui.library.selected.and_then(|id| self.ui.library.row(id)).map(|row| row.kind.as_str()),
                            playing = self.decks[self.ui.active_decks[deck]].playing,
                            adjustment = self.ui.deck_adjustment[deck].is_some(),
                            "Browse knob pressed"
                        );
                    }
                    if pressed
                        && self.ui.deck_adjustment[deck] == Some(skia_screen::DeckAdjustment::Bpm)
                    {
                        self.sides[deck].bpm_steps = None;
                        self.sides[deck].browse_press_cc = None;
                        let active = self.ui.active_decks[deck] as u8;
                        let reset = vec![0xbf, 44 + active, 127];
                        self.held_deck_buttons.press(name, &reset);
                        let _ = self.tx.send(reset);
                        return;
                    }
                    if pressed && self.ui.deck_adjustment[deck].take().is_some() {
                        self.sides[deck].browse_press_cc = None;
                        return;
                    }
                    if pressed && !self.ui.browser_screens[deck] {
                        self.ui.browser_screens[deck] = true;
                        self.sides[deck].browse_press_cc = None;
                        return;
                    }
                    if pressed {
                        if self.ui.jump_turn.take().is_some() {
                            self.sides[deck].browse_press_cc = None;
                            return;
                        }
                        self.ui.flush_playlist_scroll();
                        if !self.ui.has_track_list() && self.ui.browser_highlight().is_none() {
                            self.sides[deck].browse_press_cc = None;
                            return;
                        }
                        if let Some(row) = self.ui.browser_highlight()
                            && self.ui.library.selected != Some(row)
                            && !self.ui.has_track_list()
                        {
                            self.sides[deck].browse_press_cc = None;
                            self.pending_folder_entry =
                                Some((deck, row, std::time::Instant::now()));
                            tracing::debug!(target: "s8_browse", row, "Waiting for folder selection confirmation");
                            return;
                        }
                        self.pending_folder_entry = None;
                        let track = self
                            .ui
                            .library
                            .selected
                            .and_then(|id| self.ui.library.row(id))
                            .filter(|row| row.kind == "Track");
                        let track_selected = track.is_some();
                        let target = self.ui.active_decks[deck];
                        let retry = track_selected
                            && std::mem::take(&mut self.sides[deck].retry_load_after_pause);
                        if track_selected
                            && !retry
                            && browse_deck_playing(
                                self.decks[target].playing,
                                self.ui.decks[target].velocity,
                                self.ui.performer_decks[target].playhead_ms.is_some(),
                                self.decks[target].performer_motion_at,
                            )
                        {
                            self.ui.load_warnings[deck] = true;
                            self.sides[deck].browse_press_cc = None;
                            return;
                        }
                        self.ui.load_warnings[deck] = false;
                        if target >= 2 {
                            self.pending_track_load[target] =
                                track.map(|row| (row.clone(), self.ui.browser_cover(row.id)));
                        } else if track_selected {
                            self.loading_ab = Some((deck, std::time::Instant::now()));
                        }
                        if !track_selected {
                            self.sides[deck].browse_press_cc = None;
                            if let Some(row) = self.ui.library.selected
                                && self.ui.library.row(row).is_some()
                            {
                                self.pending_folder_entry =
                                    Some((deck, row, std::time::Instant::now()));
                            }
                            return;
                        }
                        self.sides[deck].browse_press_cc = Some(122);
                    }
                    let Some(cc) = self.sides[deck].browse_press_cc else {
                        return;
                    };
                    message[1] = cc;
                    if !pressed {
                        self.sides[deck].browse_press_cc = None;
                    }
                }
                cc if pressed
                    && let Some(mode) = self.controller.pad_mode(cc, self.sides[deck].shift) =>
                {
                    let active = self.ui.active_decks[deck];
                    if mode == PadMode::Looper {
                        self.select_looper(deck);
                    }
                    self.decks[active].pad_mode = mode;
                    self.sides[deck].displayed_pads = None;
                    self.looper.freeze_led[deck] = None;
                    if has_control {
                        update_pad_mode_leds(
                            &self.encdr,
                            device,
                            self.controller.deck_led_group(deck),
                            self.decks[active].pad_mode,
                        );
                    }
                    if mode == PadMode::Looper {
                        // The Looper belongs to no deck. Passing Freeze on would put the
                        // track into djay's Slicer.
                        return;
                    }
                    eprintln!("S8 pad mode selected: {name}");
                }
                // The release of that Freeze press.
                cc if !pressed
                    && self.controller.pad_mode(cc, false) == Some(PadMode::Looper) =>
                {
                    return;
                }
                cc @ 8..=15 => {
                    if !pressed || self.looper_pad(deck, cc) {
                        return;
                    }
                    let active = self.ui.active_decks[deck];
                    match self.decks[active]
                        .pad_mode
                        .action(active, cc, self.sides[deck].shift)
                    {
                        PadAction::Schedule(schedule_cc) => {
                            self.shifted_hot_cues.entry(name).or_insert((
                                schedule_cc,
                                deck,
                                Some(std::time::Instant::now()),
                            ));
                            return;
                        }
                        PadAction::Control(control) => message[1] = control,
                        PadAction::Solo(solo) => {
                            self.held_deck_buttons.press(name, &solo);
                            let _ = self.tx.send(solo);
                            return;
                        }
                    }
                }
                _ => {}
            }
            if (name.starts_with("left_") || name.starts_with("right_"))
                && !matches!(message[1], 3 | 121)
            {
                message[0] = 0xb0 | self.ui.active_decks[deck] as u8;
                if pressed {
                    self.held_deck_buttons.press(name, &message);
                }
            }
            let _ = self.tx.send(message);
        }
    }
    fn encoder(&mut self, side: usize, name: &'static str, delta: i32) {
        let name = self.controller.input_name(name, side);
        let loop_deck = match name {
            "loop_encoder_left" => Some(0),
            "loop_encoder_right" => Some(1),
            _ => None,
        };
        if let Some(channel) = loop_deck {
            let index = channel as usize;
            if self.controller == Controller::S5
                && self.ui.browser_screens[index]
                && self.ui.has_track_list()
                && delta != 0
            {
                self.sides[index].sort_menu_until =
                    Some(std::time::Instant::now() + Duration::from_secs(1));
                self.ui.browser_sort_menu[index] = true;
                self.ui.browser_sort.step(delta as i8);
                self.apply_browser_sort();
                return;
            }
            if delta != 0 {
                if !self.sides[channel as usize].shift {
                    self.sides[channel as usize].loop_adjusted_at = Some(std::time::Instant::now());
                }
                for _ in 0..delta.unsigned_abs() {
                    let cc = match (self.sides[channel as usize].shift, delta > 0) {
                        (true, true) => 86,
                        (true, false) => 87,
                        (false, true) => 77,
                        (false, false) => 113,
                    };
                    let status = 0xb0 | self.ui.active_decks[channel as usize] as u8;
                    let _ = self.tx.send(vec![status, cc, 127]);
                    let _ = self.tx.send(vec![status, cc, 0]);
                }
            }
        } else if delta != 0 {
            let side = match name {
                "browse_encoder_left" => Some(0),
                "browse_encoder_right" => Some(1),
                _ => None,
            };
            if let Some(side) = side
                && self.looper_browse_turn(usize::from(side), delta)
            {
                return;
            }
            if let Some(side) = side {
                let index = usize::from(side);
                let (cc, steps) = match self.ui.deck_adjustment[index] {
                    Some(skia_screen::DeckAdjustment::Bpm) => {
                        let deck = self.ui.active_decks[index];
                        let note = 32 + 2 * deck as u8 + u8::from(delta < 0);
                        let count = delta
                            .unsigned_abs()
                            .saturating_mul(if self.sides[index].shift { 10 } else { 1 });
                        tracing::debug!(target: "s8_bpm", deck = deck + 1, shift = self.sides[index].shift, count, note, "BPM adjustment");
                        let pending = self.sides[index]
                            .bpm_steps
                            .filter(|&(target, pending_note, _)| {
                                target == deck && pending_note == note
                            })
                            .map_or(0, |(_, _, count)| count);
                        self.sides[index].bpm_steps =
                            Some((deck, note, pending.saturating_add(count)));
                        return;
                    }
                    Some(skia_screen::DeckAdjustment::Key) => {
                        (if delta > 0 { 6 } else { 7 }, delta.unsigned_abs())
                    }
                    None => {
                        self.ui.browser_screens[index] = true;
                        self.pending_folder_entry = None;
                        self.sides[index].browse_touch.keep_open(std::time::Instant::now());
                        if self.sides[index].shift && self.ui.queue_jump_turn(index, delta) {
                            return;
                        }
                        self.ui.jump_turn = None;
                        let steps = self.ui.advance_playlist_highlight(delta);
                        tracing::debug!(
                            target: "s8_browse", side, delta, steps,
                            confirmed = ?self.ui.library.selected,
                            row_count = ?self.ui.library.row_count,
                            highlight = ?self.ui.browser_highlight(),
                            "Browse knob turned"
                        );
                        // Without a known row the turn would do nothing. Pass it on as plain
                        // steps, which also makes djay report the selection again.
                        let steps = if self.ui.selection_unknown() {
                            delta.unsigned_abs()
                        } else if !self.ui.has_track_list() {
                            self.folder_scroll_side = side;
                            return;
                        } else {
                            steps
                        };
                        (if delta > 0 { 76 } else { 120 }, steps)
                    }
                };
                for _ in 0..steps {
                    let channel = if self.ui.deck_adjustment[index].is_some() {
                        self.ui.active_decks[index] as u8
                    } else {
                        side
                    };
                    let _ = self.tx.send(vec![0xb0 | channel, cc, 127]);
                    let _ = self.tx.send(vec![0xb0 | channel, cc, 0]);
                }
            }
        }
    }
    fn fine_encoder(&mut self, side: usize, name: &'static str, delta: f32) {
        if let Some(mut message) =
            mapping::encoder_fine_message(self.controller.input_name(name, side), delta)
        {
            let deck = usize::from(message[0] & 0x0f);
            if self.ui.browser_screens[deck] {
                if message[1] == 72 && (self.ui.has_track_list() || self.ui.browser_sort_menu[deck])
                {
                    if delta.is_finite() && delta.abs() <= 0.25 && delta != 0.0 {
                        self.sides[deck].sort_menu_until =
                            Some(std::time::Instant::now() + Duration::from_secs(1));
                        self.ui.browser_sort_menu[deck] = true;
                        const SORT_STEP: f32 = 0.12;
                        self.sides[deck].sort_knob_delta += delta;
                        let steps = (self.sides[deck].sort_knob_delta / SORT_STEP).trunc() as i8;
                        if steps != 0 {
                            self.sides[deck].sort_knob_delta %= SORT_STEP;
                            self.ui.browser_sort.step(steps);
                            self.apply_browser_sort();
                        }
                    }
                    return;
                }
                if message[1] != 75 || !delta.is_finite() || delta == 0.0 {
                    return;
                }
                const SCRUB_STEP: f32 = 0.12;
                // A counter discontinuity can look like a large turn
                // in the opposite direction. Ignore that sample.
                const MAX_DELTA_PER_REPORT: f32 = 0.25;
                if delta.abs() > MAX_DELTA_PER_REPORT {
                    if self.trace_preview_scrub {
                        eprintln!("Preview scrub deck {}: ignored delta {delta:+.3}", deck + 1);
                    }
                    return;
                }
                self.sides[deck].preview_scrub -= delta;
                if self.sides[deck].preview_scrub.abs() >= SCRUB_STEP {
                    let value = if self.sides[deck].preview_scrub > 0.0 {
                        1
                    } else {
                        127
                    };
                    self.sides[deck].preview_scrub %= SCRUB_STEP;
                    let now = std::time::Instant::now();
                    if self.sides[deck]
                        .preview_scrub_sent_at
                        .is_some_and(|last| now.duration_since(last) < Duration::from_millis(120))
                    {
                        return;
                    }
                    self.sides[deck].preview_scrub_sent_at = Some(now);
                    if self.trace_preview_scrub {
                        eprintln!(
                            "Preview scrub deck {}: delta={delta:+.3} CC70={value}",
                            deck + 1
                        );
                    }
                    let _ = self.tx.send(vec![message[0], 70, value]);
                }
                return;
            }
            message[0] = 0xb0 | self.ui.active_decks[deck] as u8;
            let _ = self.tx.send(message);
        }
    }
}
