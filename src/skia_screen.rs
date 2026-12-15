use crate::telemetry::{DeckUpdate, LibrarySnapshot, LibrarySort, LibraryUpdate};
use crate::track_comments::TrackComments;
use crate::{controller::Controller, performer};
use encdr_skia::{
    Canvas, Color, Data, Font, FontMgr, FontStyle, Image, Paint, PaintStyle, PathBuilder, Rect,
    RuntimeEffect, SkiaDualScreenView, SkiaGpuContext, SkiaScreenView, Typeface,
};
use std::time::{Duration, Instant};
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

mod browser;
mod deck;
mod drawing;
mod waveform;
use browser::*;
use deck::*;
use drawing::*;
use waveform::*;

const SCREEN_W: f32 = 480.0;
const SCREEN_H: f32 = 272.0;
const DETAIL_WINDOWS: [f64; 5] = [3.0, 6.0, 12.0, 24.0, 48.0];
const OVERVIEW_TOP: f32 = 88.0;
const OVERVIEW_HEIGHT: f32 = 27.0;
const DETAIL_TOP: f32 = SCREEN_H / 2.0;
const DETAIL_BOTTOM: f32 = SCREEN_H;
const DETAIL_HEIGHT: f32 = DETAIL_BOTTOM - DETAIL_TOP;
const DETAIL_CENTER: f32 = (DETAIL_TOP + DETAIL_BOTTOM) / 2.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DeckAdjustment {
    Bpm,
    Key,
}

pub struct ScreenState {
    pub browser_screens: [bool; 2],
    pub browser_sort_menu: [bool; 2],
    pub browser_sort: LibrarySort,
    pub load_warnings: [bool; 2],
    pub loop_overlays: [bool; 2],
    pub deck_adjustment: [Option<DeckAdjustment>; 2],
    detail_zoom: [usize; 2],
    pub decks: [DeckUpdate; 4],
    telemetry_covers: [Option<Image>; 4],
    pub deck_covers: [Option<Image>; 4],
    pub performer_decks: [performer::DeckDisplay; 4],
    pub performer_palette: Option<Box<[[u8; 3]; 256]>>,
    pub active_decks: [usize; 2],
    pub library: LibrarySnapshot,
    browser_artwork: HashMap<u32, Image>,
    row_covers: HashMap<u32, Image>,
    playlist_highlight: Option<u32>,
    folder_step_in_flight: Option<u32>,
    leaving_library_count: Option<Option<u64>>,
    library_count_before_title: bool,
    opening_playlist: bool,
    library_settle_until: Option<Instant>,
    pub track_comments: TrackComments,
}

pub enum ControllerScreens {
    Dual(SkiaDualScreenView),
    Single(SkiaScreenView),
    Pair(SkiaScreenView, SkiaScreenView),
}

impl Default for ScreenState {
    fn default() -> Self {
        Self {
            browser_screens: [false; 2],
            browser_sort_menu: [false; 2],
            browser_sort: LibrarySort::default(),
            load_warnings: [false; 2],
            loop_overlays: [false; 2],
            deck_adjustment: [None; 2],
            detail_zoom: [2; 2],
            decks: std::array::from_fn(|_| DeckUpdate::default()),
            telemetry_covers: Default::default(),
            deck_covers: std::array::from_fn(|_| None),
            performer_decks: std::array::from_fn(|_| performer::DeckDisplay::default()),
            performer_palette: None,
            active_decks: [0, 1],
            library: LibrarySnapshot::default(),
            browser_artwork: HashMap::new(),
            row_covers: HashMap::new(),
            playlist_highlight: None,
            folder_step_in_flight: None,
            leaving_library_count: None,
            library_count_before_title: false,
            opening_playlist: false,
            library_settle_until: None,
            track_comments: TrackComments::default(),
        }
    }
}

impl ScreenState {
    // MIDI reuses the same Arc while the artwork is unchanged.
    pub fn update_deck(&mut self, index: usize, update: DeckUpdate) {
        let old = &self.decks[index].artwork;
        let new = &update.artwork;
        if !matches!((old,new),(Some(a),Some(b)) if Arc::ptr_eq(a,b)) {
            self.telemetry_covers[index] = new
                .as_ref()
                .and_then(|bytes| Image::from_encoded(Data::new_copy(bytes.as_slice())));
        }
        self.decks[index] = update;
    }

    fn cover(&self, index: usize) -> Option<&Image> {
        if self.decks[index].artwork.is_some() {
            self.telemetry_covers[index].as_ref()
        } else {
            self.deck_covers[index].as_ref()
        }
    }

    pub fn has_track_list(&self) -> bool {
        !self.library_navigation_pending()
            && self.library.rows.iter().any(|row| row.kind == "Track")
    }

    pub fn refresh_sorted_library(&mut self) {
        self.playlist_highlight = None;
        self.folder_step_in_flight = None;
        self.library.rows.clear();
        self.row_covers.clear();
    }

    pub fn browser_cover(&self, row: u32) -> Option<Image> {
        self.row_covers.get(&row).cloned()
    }

    pub fn update_browser_artwork(&mut self, index: u32, bytes: &[u8]) {
        if let Some(image) = Image::from_encoded(Data::new_copy(bytes)) {
            let Ok(mut surface) = SkiaGpuContext::cpu().create_surface(25, 25) else {
                return;
            };
            surface.canvas().clear(Color::TRANSPARENT);
            draw_cover(surface.canvas(), &image, Rect::from_wh(25.0, 25.0));
            let cover = surface.image_snapshot();
            self.browser_artwork.insert(index, cover.clone());
            for row in &self.library.rows {
                if row.art_index == Some(index) {
                    self.row_covers
                        .entry(row.id)
                        .or_insert_with(|| cover.clone());
                }
            }
        } else {
            self.browser_artwork.remove(&index);
        }
    }

    pub fn update_library(&mut self, mut update: LibraryUpdate) {
        let title_changed = update
            .title
            .as_ref()
            .is_some_and(|title| *title != self.library.title);
        if let Some(old_count) = self.leaving_library_count {
            if !title_changed
                && !update
                    .row_count
                    .is_some_and(|count| Some(count) != old_count)
            {
                return;
            }
            self.leaving_library_count = None;
            self.library_count_before_title = !title_changed && update.row_count.is_some();
            if !self.opening_playlist {
                self.library_settle_until = Some(Instant::now() + Duration::from_millis(150));
            }
        }
        if title_changed {
            if std::mem::take(&mut self.library_count_before_title) {
                // The new count can arrive before the new title. Keep it
                // when the title change invalidates the previous snapshot.
                update.row_count = update.row_count.or(self.library.row_count);
                update.selected = update.selected.or(self.library.selected);
                if self.opening_playlist
                    && update.rows.is_empty()
                    && self.library.rows.iter().all(|row| row.kind == "Track")
                {
                    update.rows = std::mem::take(&mut self.library.rows);
                }
            }
            self.row_covers.clear();
        }
        if let Some(count) = update.row_count {
            self.row_covers.retain(|id, _| u64::from(*id) < count);
        }
        for row in &update.rows {
            let same_track = self.library.row(row.id).is_some_and(|old| {
                old.kind == row.kind
                    && old.title == row.title
                    && old.artist == row.artist
                    && (row.art_index.is_none() || old.art_index == row.art_index)
            });
            if !same_track {
                self.row_covers.remove(&row.id);
            }
            if let Some(cover) = row
                .art_index
                .and_then(|index| self.browser_artwork.get(&index))
            {
                self.row_covers
                    .entry(row.id)
                    .or_insert_with(|| cover.clone());
            }
        }
        let list_changed = title_changed
            || update.row_count.is_some_and(|count| {
                self.library
                    .row_count
                    .is_some_and(|old_count| old_count != count)
            });
        if list_changed {
            self.folder_step_in_flight = None;
            self.playlist_highlight = None;
        } else if let Some(row) = update.selected
            && let Some(expected) = self.folder_step_in_flight
        {
            let between = self.library.selected.is_some_and(|previous| {
                (previous.min(expected)..=previous.max(expected)).contains(&row)
            });
            if row == expected {
                self.folder_step_in_flight = None;
            } else if !between {
                self.folder_step_in_flight = None;
                self.playlist_highlight = None;
            }
        }
        if self.folder_step_in_flight.is_none()
            && update
                .selected
                .is_some_and(|row| self.playlist_highlight == Some(row))
        {
            self.playlist_highlight = None;
        }
        self.library.apply(update);
    }

    pub fn await_library_navigation(&mut self, opening_playlist: bool) {
        self.browser_sort_menu = [false; 2];
        self.playlist_highlight = None;
        self.folder_step_in_flight = None;
        if self.leaving_library_count.is_none() {
            self.leaving_library_count = Some(self.library.row_count);
        }
        self.library_settle_until = None;
        self.library_count_before_title = false;
        self.opening_playlist = opening_playlist;
        self.library.row_count = None;
        self.library.selected = None;
        self.library.rows.clear();
        self.row_covers.clear();
    }

    pub fn advance_playlist_highlight(&mut self, steps: i32) -> u32 {
        if self.library_navigation_pending() {
            return 0;
        }
        let Some(count) = self.library.row_count else {
            return 0;
        };
        let Some(last) = count.checked_sub(1) else {
            return 0;
        };
        let Some(selected) = self
            .playlist_highlight
            .or(self.library.selected)
            .filter(|&row| u64::from(row) <= last)
        else {
            return 0;
        };

        // Use the last requested row while djay is catching up, so a fast turn
        // or a turn on the other deck cannot overshoot the current list.
        let last = u32::try_from(last).unwrap_or(u32::MAX);
        let first = u32::from(self.library.is_current_folder_header(0));
        let last = if last > 0 && self.library.is_current_folder_header(last) {
            last - 1
        } else {
            last
        };
        if first > last {
            return 0;
        }
        let next = selected.saturating_add_signed(steps).clamp(first, last);
        if (steps > 0 && next <= selected) || (steps < 0 && next >= selected) || steps == 0 {
            return 0;
        }
        self.playlist_highlight = Some(next);
        selected.abs_diff(next)
    }

    pub fn browser_highlight(&self) -> Option<u32> {
        self.playlist_highlight
            .or(self.library.selected)
            .filter(|&row| !self.library.is_current_folder_header(row))
    }

    pub fn next_folder_scroll(&mut self) -> Option<i32> {
        if self.library_navigation_pending() || self.folder_step_in_flight.is_some() {
            return None;
        }
        let current = self.library.selected?;
        let target = self.playlist_highlight?;
        let direction = match target.cmp(&current) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => return None,
            std::cmp::Ordering::Greater => 1,
        };
        let count = self.library.row_count?;
        let first = u32::from(self.library.is_current_folder_header(0));
        let last = u32::try_from(count.checked_sub(1)?).unwrap_or(u32::MAX);
        let last = last.saturating_sub(u32::from(self.library.is_current_folder_header(last)));
        let next = current.checked_add_signed(direction)?;
        if !(first..=last).contains(&next) {
            self.playlist_highlight = None;
            return None;
        }

        // Keep the last three rows in either direction on single-step
        // confirmation. Batch only through rows we know are in this list.
        let distance_to_edge = if direction > 0 {
            last.saturating_sub(current)
        } else {
            current.saturating_sub(first)
        };
        let limit = current
            .abs_diff(target)
            .min(distance_to_edge.saturating_sub(3).clamp(1, 8));
        let count = (1..=limit)
            .map_while(|step| current.checked_add_signed(direction * step as i32))
            .take_while(|&row| self.library.row(row).is_some())
            .count() as i32;
        if count == 0 {
            return None;
        }
        let steps = count * direction;
        self.folder_step_in_flight = current.checked_add_signed(steps);
        Some(steps)
    }

    pub fn next_uncached_folder_row(&self) -> Option<u32> {
        let current = self.library.selected?;
        let target = self.playlist_highlight?;
        let next = if target > current {
            current.checked_add(1)?
        } else if target < current {
            current.checked_sub(1)?
        } else {
            return None;
        };
        (self.library.row(next).is_none()).then_some(next)
    }

    fn library_navigation_pending(&self) -> bool {
        self.leaving_library_count.is_some()
            || self
                .library_settle_until
                .is_some_and(|until| self.library.row_count.is_none() || Instant::now() < until)
    }

    pub fn toggle_adjustment(&mut self, deck: usize, mode: DeckAdjustment) {
        if !self.browser_screens[deck] {
            let adjustment = &mut self.deck_adjustment[deck];
            *adjustment = (*adjustment != Some(mode)).then_some(mode);
        }
    }

    pub fn adjust_detail_zoom(&mut self, deck: usize, step: isize) {
        let zoom = &mut self.detail_zoom[deck];
        *zoom = zoom
            .saturating_add_signed(step)
            .min(DETAIL_WINDOWS.len() - 1);
    }

    pub fn create_views(
        encdr: &encdr::Encdr,
        devices: [encdr::core::event::DeviceId; 2],
        controller: Controller,
    ) -> Result<ControllerScreens, String> {
        match controller {
            Controller::S8 | Controller::S5 => {
                SkiaDualScreenView::for_device(encdr, devices[0]).map(ControllerScreens::Dual)
            }
            Controller::D2 => {
                SkiaScreenView::for_device(encdr, devices[0]).map(ControllerScreens::Single)
            }
            Controller::D2Pair => Ok(ControllerScreens::Pair(
                SkiaScreenView::for_device(encdr, devices[0])?,
                SkiaScreenView::for_device(encdr, devices[1])?,
            )),
        }
    }

    pub fn draw(
        &self,
        views: &mut ControllerScreens,
        encdr: &encdr::Encdr,
        backlog_limit: usize,
    ) -> Result<(), String> {
        let highlighted_row = self.browser_highlight();
        let render = |canvas: &Canvas, first: usize, count: usize| {
            canvas.clear(Color::from_rgb(8, 11, 14));
            for position in 0..count {
                let i = first + position;
                let x = position as f32 * SCREEN_W;
                canvas.save();
                canvas.translate((x, 0.0));
                canvas.clip_rect(Rect::from_wh(SCREEN_W, SCREEN_H), None, None);
                if self.browser_screens[i] {
                    if self.library_navigation_pending() {
                        fill(
                            canvas,
                            0.0,
                            0.0,
                            SCREEN_W,
                            SCREEN_H,
                            Color::from_rgb(12, 16, 20),
                        );
                        draw_value_overlay(canvas, "Opening list…", None);
                    } else {
                        draw_browser(
                            canvas,
                            self.active_decks[i],
                            &self.library,
                            highlighted_row,
                            &self.row_covers,
                            self.browser_sort,
                        );
                        if self.browser_sort_menu[i] {
                            draw_browser_sort(canvas, self.browser_sort);
                        }
                    }
                    if self.load_warnings[i] {
                        draw_load_warning(canvas);
                    }
                } else {
                    let index = self.active_decks[i];
                    let deck = &self.decks[index];
                    let comment = self
                        .track_comments
                        .get(deck.title.as_deref(), deck.artist.as_deref());
                    draw_deck(
                        canvas,
                        index,
                        deck,
                        self.cover(index),
                        &self.performer_decks[index],
                        self.performer_palette.as_deref(),
                        DETAIL_WINDOWS[self.detail_zoom[i]],
                        comment,
                    );
                    if let Some(mode) = self.deck_adjustment[i] {
                        let (label, offset) = match mode {
                            DeckAdjustment::Bpm => {
                                let performer = &self.performer_decks[index];
                                let bpm = displayed_bpm(deck, performer);
                                let percent = displayed_bpm_percent(deck, performer);
                                (
                                    bpm.map(|bpm| format!("{bpm:.1}")),
                                    bpm.zip(percent).map(|(bpm, percent)| {
                                        let initial = bpm / (1.0 + percent / 100.0);
                                        let tenths =
                                            (bpm * 10.0).round() - (initial * 10.0).round();
                                        format!("{:+.1} BPM  ({percent:+.2}%)", tenths / 10.0)
                                    }),
                                )
                            }
                            DeckAdjustment::Key => (
                                deck.key.as_deref().map(open_key),
                                deck.key_offset
                                    .map(|offset| format!("{offset:+} semitones")),
                            ),
                        };
                        draw_value_overlay(
                            canvas,
                            label.as_deref().unwrap_or("—"),
                            offset.as_deref(),
                        );
                    } else if self.loop_overlays[i]
                        && let Some(label) =
                            deck.loop_label.as_deref().filter(|label| !label.is_empty())
                    {
                        draw_value_overlay(canvas, label, None);
                    }
                }
                canvas.restore();
            }
        };
        match views {
            ControllerScreens::Dual(view) => view.draw(encdr, |canvas| render(canvas, 0, 2)),
            ControllerScreens::Single(view) => view.draw(encdr, |canvas| render(canvas, 0, 1)),
            ControllerScreens::Pair(left, right) => {
                if encdr.screen_backlog(left.device_id()) <= backlog_limit {
                    left.draw(encdr, |canvas| render(canvas, 0, 1))?;
                }
                if encdr.screen_backlog(right.device_id()) <= backlog_limit {
                    right.draw(encdr, |canvas| render(canvas, 1, 1))?;
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod browser_tests {
    use super::*;

    #[test]
    fn folder_scroll_fetches_an_uncached_row_before_moving() {
        let mut screen = ScreenState::default();
        screen.update_library(LibraryUpdate {
            row_count: Some(92),
            selected: Some(59),
            ..Default::default()
        });
        assert_eq!(screen.advance_playlist_highlight(8), 8);
        assert_eq!(screen.next_folder_scroll(), None);
        assert_eq!(screen.next_uncached_folder_row(), Some(60));

        screen.update_library(LibraryUpdate {
            rows: vec![crate::telemetry::LibraryRow {
                id: 60,
                ..Default::default()
            }],
            ..Default::default()
        });
        assert_eq!(screen.next_folder_scroll(), Some(1));
        assert_eq!(screen.next_folder_scroll(), None);
    }

    #[test]
    fn folder_scroll_batches_in_the_middle_and_single_steps_at_the_edge() {
        let mut screen = ScreenState::default();
        screen.update_library(LibraryUpdate {
            row_count: Some(12),
            selected: Some(2),
            rows: (0..12)
                .map(|id| crate::telemetry::LibraryRow {
                    id,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        assert_eq!(screen.advance_playlist_highlight(12), 9);
        assert_eq!(screen.next_folder_scroll(), Some(6));
        screen.update_library(LibraryUpdate {
            selected: Some(5),
            ..Default::default()
        });
        assert_eq!(screen.next_folder_scroll(), None);
        screen.update_library(LibraryUpdate {
            selected: Some(8),
            ..Default::default()
        });
        assert_eq!(screen.next_folder_scroll(), Some(1));
    }

    #[test]
    fn folder_scroll_waits_for_confirmation_and_discards_unexpected_moves() {
        let mut screen = ScreenState::default();
        screen.update_library(LibraryUpdate {
            row_count: Some(6),
            selected: Some(1),
            rows: (0..6)
                .map(|id| crate::telemetry::LibraryRow {
                    id,
                    kind: "Playlist".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        assert_eq!(screen.advance_playlist_highlight(4), 4);
        assert_eq!(screen.next_folder_scroll(), Some(1));
        assert_eq!(screen.next_folder_scroll(), None);
        screen.update_library(LibraryUpdate {
            selected: Some(2),
            ..Default::default()
        });
        assert_eq!(screen.next_folder_scroll(), Some(1));
        screen.update_library(LibraryUpdate {
            selected: Some(0),
            ..Default::default()
        });
        assert_eq!(screen.next_folder_scroll(), None);
        assert_eq!(screen.browser_highlight(), Some(0));
    }

    #[test]
    fn browse_stops_before_current_folder_header() {
        let mut screen = ScreenState::default();
        screen.update_library(LibraryUpdate {
            title: Some("Disco".into()),
            row_count: Some(3),
            selected: Some(2),
            rows: vec![crate::telemetry::LibraryRow {
                title: "Disco".into(),
                kind: "Folder".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        assert_eq!(screen.advance_playlist_highlight(-3), 1);
        assert_eq!(screen.browser_highlight(), Some(1));
        assert_eq!(screen.advance_playlist_highlight(-1), 0);
    }

    #[test]
    fn playlist_keeps_early_track_rows_when_title_arrives_last() {
        let mut screen = ScreenState::default();
        screen.library.title = "Folder".into();
        screen.library.row_count = Some(92);
        screen.await_library_navigation(true);
        screen.update_library(LibraryUpdate {
            row_count: Some(3),
            selected: Some(0),
            rows: vec![crate::telemetry::LibraryRow {
                kind: "Track".into(),
                title: "First song".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        screen.update_library(LibraryUpdate {
            title: Some("Playlist".into()),
            ..Default::default()
        });

        assert_eq!(screen.library.row_count, Some(3));
        assert_eq!(screen.library.row(0).unwrap().title, "First song");
        assert!(!screen.library_navigation_pending());
    }

    #[test]
    fn browse_turns_stop_at_folder_edges_before_djay_confirms() {
        let mut screen = ScreenState::default();
        screen.update_library(LibraryUpdate {
            title: Some("Folder".into()),
            row_count: Some(5),
            selected: Some(2),
            ..LibraryUpdate::default()
        });

        assert_eq!(screen.advance_playlist_highlight(8), 2);
        assert_eq!(screen.browser_highlight(), Some(4));
        screen.update_library(LibraryUpdate {
            selected: Some(1),
            ..LibraryUpdate::default()
        });
        assert_eq!(screen.advance_playlist_highlight(1), 0);
        screen.update_library(LibraryUpdate {
            selected: Some(3),
            ..LibraryUpdate::default()
        });
        assert_eq!(screen.advance_playlist_highlight(1), 0);
        assert_eq!(screen.advance_playlist_highlight(-8), 4);
        assert_eq!(screen.advance_playlist_highlight(-1), 0);

        screen.await_library_navigation(false);
        screen.update_library(LibraryUpdate {
            row_count: Some(5),
            selected: Some(2),
            ..LibraryUpdate::default()
        });
        assert_eq!(screen.library.selected, None);
        assert_eq!(screen.advance_playlist_highlight(1), 0);
        screen.update_library(LibraryUpdate {
            title: Some("Parent".into()),
            row_count: Some(10),
            selected: Some(4),
            ..LibraryUpdate::default()
        });
        assert!(screen.library_navigation_pending());
        screen.library_settle_until = Some(Instant::now());
        assert_eq!(screen.advance_playlist_highlight(1), 1);
    }
}

#[test]
fn deck_artwork_is_reused_and_cleared_independently() {
    let mut ui = ScreenState::default();
    let bytes = Arc::new(vec![
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240,
        31, 0, 5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ]);
    let update = || DeckUpdate {
        artwork: Some(bytes.clone()),
        ..Default::default()
    };
    ui.update_deck(0, update());
    let id = ui.cover(0).unwrap().unique_id();
    ui.update_deck(0, update());
    assert_eq!(ui.cover(0).unwrap().unique_id(), id);
    ui.deck_covers[1] = ui.cover(0).cloned();
    ui.update_deck(0, DeckUpdate::default());
    assert!(ui.cover(0).is_none());
    assert_eq!(ui.cover(1).unwrap().unique_id(), id);
}
