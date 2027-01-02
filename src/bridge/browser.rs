use super::*;
impl Bridge {
    pub(super) fn apply_browser_sort(&mut self) {
        // SYSTEM ONE sets both the field and direction in a single command.
        let _ = self.tx.send(telemetry::library_sort(self.ui.browser_sort));
        self.sort_refresh = true;
    }

    pub(super) fn tick_browser(&mut self) {
        for side in 0..2 {
            let waiting = self.ui.browser_wait().is_some();
            let now = std::time::Instant::now();
            let touch = &mut self.sides[side].browse_touch;
            if waiting || self.ui.browser_sort_menu[side] {
                touch.keep_open(now);
            }
            if touch.should_close(now) {
                self.ui.browser_screens[side] = false;
            }
            if !self.ui.browser_screens[side] {
                touch.closed();
            }
        }
        self.ui.opening_queued = self.pending_folder_entry.is_some();
        self.loading_ab = self
            .loading_ab
            .filter(|&(side, at)| {
                self.ui.browser_screens[side] && at.elapsed() < Duration::from_secs(15)
            });
        if self.pending_track_load.iter().any(Option::is_some) {
            self.ui.loading_track_since.get_or_insert_with(Instant::now);
        } else {
            self.ui.loading_track_since = self.loading_ab.map(|(_, at)| at);
        }
        if let Some(action) = self.ui.library_wait_action() {
            tracing::debug!(target: "s8_browse", ?action, "djay is slow to show the opened list");
            let _ = self.tx.send(telemetry::library_viewport(0));
            self.last_library_viewport = None;
        }
        for side in 0..2 {
            self.ui.browser_sort_menu[side] = self.ui.browser_screens[side]
                && (self.ui.has_track_list() || self.ui.browser_sort_menu[side])
                && (self.sides[side].sort_knob_touched
                    || self.sides[side]
                        .sort_menu_until
                        .is_some_and(|until| std::time::Instant::now() < until));
            if !self.ui.browser_sort_menu[side] {
                self.sides[side].sort_knob_delta = 0.0;
            }
        }
        if self.sort_refresh {
            self.sort_refresh = false;
            if let Some(row) = self.ui.browser_highlight() {
                self.ui.refresh_sorted_library();
                let _ = self
                    .tx
                    .send(telemetry::library_viewport(row.saturating_sub(3)));
                self.last_library_viewport =
                    Some((row.saturating_sub(3), std::time::Instant::now()));
            }
        }

        match self.ui.next_jump_move() {
            Some(skia_screen::JumpMove::Fetch(first)) => {
                if self.last_library_viewport.is_none_or(|(row, at)| {
                    row != first || at.elapsed() >= Duration::from_millis(400)
                }) {
                    self.last_library_viewport = Some((first, std::time::Instant::now()));
                    let _ = self.tx.send(telemetry::library_viewport(first));
                }
                return;
            }
            Some(skia_screen::JumpMove::Select(row)) => {
                tracing::debug!(target:"s8_browse", row, field=self.ui.browser_sort.label(), "Shift browse group jump");
                if self.tx.send(telemetry::library_current_row(row)).is_ok() {
                    // SYSTEM ONE does not always echo the selected row.
                    self.ui.library.selected = Some(row);
                    self.last_library_viewport = None;
                }
            }
            None => {}
        }

        if let Some(side) = self.ui.take_folder_focus() {
            let status = 0xb0 | side as u8;
            let _ = self.tx.send(vec![status, 76, 127]);
            let _ = self.tx.send(vec![status, 76, 0]);
            tracing::debug!(target:"s8_browse",side,"Focusing first playlist after folder entry");
            return;
        }

        if self.ui.browser_screens.contains(&true)
            && !self.ui.has_track_list()
            && let Some(steps) = self.ui.next_folder_scroll()
        {
            let absolute = self.ui.pending_native_row();
            let jump = self.ui.pending_jump_from();
            let mode = if jump.is_some() {
                "jump"
            } else if absolute.is_some() {
                "system-one"
            } else if self.ui.direct_browse {
                "direct"
            } else if self.ui.use_rotary_for_pending_step() {
                "rotary"
            } else {
                "buttons"
            };
            tracing::debug!(target:"s8_browse", mode, steps, confirmed=?self.ui.library.selected, target_row=?self.ui.browser_highlight(), "Sending folder scroll");
            let status = 0xb0 | self.folder_scroll_side;
            if let Some(row) = jump {
                let _ = self.tx.send(telemetry::library_current_row(row));
            }
            // Use explicit Up/Down buttons near an edge to avoid rotary acceleration.
            if let Some(row) = absolute {
                tracing::debug!(target:"s8_browse", row, "Sending SYSTEM ONE SetLibraryCurrentRow");
                let _ = self.tx.send(telemetry::library_current_row(row));
            } else if self.ui.use_rotary_for_pending_step() {
                let _ = self.tx.send(rotary_message(self.folder_scroll_side, steps));
            } else {
                let cc = if steps > 0 { 76 } else { 120 };
                for _ in 0..steps.unsigned_abs() {
                    let _ = self.tx.send(vec![status, cc, 127]);
                    let _ = self.tx.send(vec![status, cc, 0]);
                }
            }
        }

        if let Some((side, row, started)) = self.pending_folder_entry {
            if !self.ui.browser_screens[side]
                || self.ui.browser_highlight() != Some(row)
                || started.elapsed() >= Duration::from_secs(15)
            {
                self.pending_folder_entry = None;
            } else if self.ui.folder_confirmed(row)
                && let Some(item) = self.ui.library.row(row).filter(|item| item.kind != "Track")
            {
                let kind = item.kind.clone();
                tracing::debug!(target:"s8_browse",side,kind,"Entering library item");
                self.pending_folder_entry = None;
                self.ui.enter_library_item(side, &kind);
                self.last_library_viewport = None;
                // djay's Library Select opens playlist contents as well as folders.
                let status = 0xb0 | side as u8;
                let _ = self.tx.send(vec![status, 121, 127]);
                let _ = self.tx.send(vec![status, 121, 0]);
                tracing::debug!(target: "s8_browse", row, "Opening confirmed library item");
            }
        }

        if self.ui.browser_screens.contains(&true)
            && let Some(row) = self
                .ui
                .browser_highlight()
                .or_else(|| self.ui.library.row_count.map(|_| 0))
            && let Some(missing) = (!self.ui.has_track_list())
                .then(|| self.ui.next_uncached_folder_row())
                .flatten()
                .or_else(|| self.ui.library.missing_browser_row(row))
            && self
                .last_library_viewport
                .is_none_or(|(requested, sent_at)| {
                    let interval = if requested == missing { 400 } else { 120 };
                    sent_at.elapsed() >= Duration::from_millis(interval)
                })
        {
            self.last_library_viewport = Some((missing, std::time::Instant::now()));
            let _ = self.tx.send(telemetry::library_viewport(missing));
            tracing::debug!(target: "s8_browse", row, missing, "Requested library viewport");
        }
    }
}

fn rotary_message(side: u8, steps: i32) -> Vec<u8> {
    vec![0xb0 | side, 71, (64 + steps.clamp(-63, 63)) as u8]
}

#[test]
fn relative_rotary_encodes_both_sides() {
    assert_eq!(rotary_message(0, 13), [0xb0, 71, 77]);
    assert_eq!(rotary_message(1, -5), [0xb1, 71, 59]);
}
