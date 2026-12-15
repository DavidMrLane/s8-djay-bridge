use super::*;
impl Bridge {
    pub(super) fn tick_browser(&mut self) {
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

        if self.ui.browser_screens.contains(&true)
            && !self.ui.has_track_list()
            && let Some(steps) = self.ui.next_folder_scroll()
        {
            let status = 0xb0 | self.folder_scroll_side;
            let cc = if steps > 0 { 76 } else { 120 };
            for _ in 0..steps.unsigned_abs() {
                let _ = self.tx.send(vec![status, cc, 127]);
                let _ = self.tx.send(vec![status, cc, 0]);
            }
        }

        if let Some((side, row, started)) = self.pending_folder_entry {
            if !self.ui.browser_screens[side] || started.elapsed() >= Duration::from_secs(5) {
                self.pending_folder_entry = None;
            } else if self.ui.library.selected == Some(row)
                && let Some(item) = self.ui.library.row(row).filter(|item| item.kind != "Track")
            {
                let opening_playlist = item.kind == "Playlist";
                self.pending_folder_entry = None;
                self.ui.await_library_navigation(opening_playlist);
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
