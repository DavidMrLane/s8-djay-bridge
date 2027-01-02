use crate::beatgrid::Grid;
use crate::looper_pack::{LooperPack, PackEntry};
use crate::telemetry::{DeckUpdate, LibrarySnapshot, LibrarySort, LibraryUpdate};
use crate::track_comments::TrackComments;
use crate::{controller::Controller, performer};
use encdr_skia::{
    Canvas, Color, Data, Font, FontMgr, FontStyle, Image, Paint, PaintStyle, PathBuilder, RRect,
    Rect, RuntimeEffect, SkiaDualScreenView, SkiaGpuContext, SkiaScreenView, Typeface,
};
use std::time::{Duration, Instant};
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

mod browser;
mod jumps;
pub use jumps::JumpMove;
mod deck;
mod drawing;
mod looper;
mod waveform;
use browser::*;
use deck::*;
use drawing::*;
use looper::*;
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
/// How both screens draw the waveforms. A screen button switches between the two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WaveformStyle {
    /// Centred playhead and djay's own colours on every overview.
    #[default]
    Original,
    /// Playhead left of centre, cue names, dimmed played part, blinking last 30 seconds and
    /// whole-track overviews on decks C/D.
    Alternate,
}

impl WaveformStyle {
    pub fn toggled(self) -> Self {
        match self {
            Self::Original => Self::Alternate,
            Self::Alternate => Self::Original,
        }
    }

    /// Playhead position across the detail waveform (0.5 = centre).
    fn playhead_fraction(self) -> f64 {
        match self {
            Self::Original => 0.5,
            Self::Alternate => 0.3,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DeckAdjustment {
    Bpm,
    Key,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LibraryWait {
    /// Ask djay to send the current list again.
    AskAgain,
}

// A CC71 request for 22 rows produced only four selection updates in djay.
// Never wait for a larger move than the controller feed has confirmed.
const ROTARY_BATCH: u32 = 4;

struct FolderStep {
    edge_step: bool,
    native: bool,
    /// Row to select directly before taking the last step with the Browse buttons.
    jump_from: Option<u32>,
    sent_at: Instant,
    expected: u32,
}

// djay loads every playlist a relative move crosses (seconds each with Apple Music).
const JUMP_ROWS: u32 = 3;
/// Just after opening, djay can take over 5 seconds to show one Apple Music playlist.
const JUMP_TIMEOUT: Duration = Duration::from_secs(15);

pub struct ScreenState {
    pub browser_screens: [bool; 2],
    pub browser_sort_menu: [bool; 2],
    pub browser_sort: LibrarySort,
    pub load_warnings: [bool; 2],
    pub loop_overlays: [bool; 2],
    pub deck_adjustment: [Option<DeckAdjustment>; 2],
    detail_zoom: [usize; 2],
    pub waveform_style: WaveformStyle,
    pub frame_marker: Option<u16>,
    pub marker_side: Option<usize>,
    pub detail_positions: [Option<f64>; 4],
    pub decks: [DeckUpdate; 4],
    telemetry_covers: [Option<Image>; 4],
    pub deck_covers: [Option<Image>; 4],
    pub performer_decks: [performer::DeckDisplay; 4],
    pub performer_palette: Option<Box<[[u8; 3]; 256]>>,
    pub active_decks: [usize; 2],
    pub library: LibrarySnapshot,
    browser_artwork: HashMap<u32, Image>,
    row_covers: HashMap<u32, Image>,
    jump_popup: Option<jumps::Popup>,
    pub jump_turn: Option<jumps::JumpTurn>,
    playlist_highlight: Option<u32>,
    playlist_send_after: Option<Instant>,
    pub rotary_browse: bool,
    pub direct_browse: bool,
    pub system_one_browse: bool,
    folder_step_in_flight: Option<FolderStep>,
    leaving_library_count: Option<Option<u64>>,
    library_count_before_title: bool,
    opening_playlist: bool,
    entered_folder_side: Option<usize>,
    library_settle_until: Option<Instant>,
    /// When the bridge started waiting for djay to show a newly opened list.
    library_wait_started: Option<Instant>,
    library_wait_nudged_at: Option<Instant>,
    empty_list_since: Option<Instant>,
    /// Cross long playlist lists with one direct selection plus one button step.
    pub jump_browse: bool,
    jump_rows_wait: Option<Instant>,
    /// Since the last turn that djay has not caught up with.
    lagging_since: Option<Instant>,
    /// A press on Browse is waiting for djay to reach the highlighted row.
    pub opening_queued: bool,
    /// Since a track was sent to a deck that has not confirmed it.
    pub loading_track_since: Option<Instant>,
    pub track_comments: TrackComments,
    /// Looper page (0-based) per side while that side's pads are in Looper mode.
    pub looper_screens: [Option<u8>; 2],
    /// djay Looper track volumes (0–1), once known from the faders or djay's feedback.
    pub looper_volumes: [Option<f32>; 8],
    /// Playing loops per Looper track, one bit per sample (bit 0 = loop 1).
    pub looper_playing: [u8; 8],
    /// djay's active Looper pack, once read from djay's files.
    pub looper_pack: Option<Arc<LooperPack>>,
    /// Physical Looper fader positions not yet caught up with the volume (soft takeover).
    pub looper_ghosts: [Option<f32>; 8],
    /// Looper packs on this Mac, and the highlighted one per side while the pack picker is open.
    pub looper_pack_list: Vec<PackEntry>,
    pub looper_pack_picker: [Option<usize>; 2],
    /// Looper pack pictures, shrunk for the screen, by pack id.
    looper_images: HashMap<String, Image>,
    /// Decks C/D beat grids from djay's analysis files.
    pub performer_grids: [Option<Arc<Grid>>; 4],
    /// Decks C/D whole-track waveforms computed from the audio file, with the track's title.
    pub file_overviews: [Option<(String, Arc<crate::file_waveform::FileWave>)>; 4],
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
            waveform_style: WaveformStyle::default(),
            decks: std::array::from_fn(|_| DeckUpdate::default()),
            telemetry_covers: Default::default(),
            deck_covers: std::array::from_fn(|_| None),
            performer_decks: std::array::from_fn(|_| performer::DeckDisplay::default()),
            performer_palette: None,
            active_decks: [0, 1],
            library: LibrarySnapshot::default(),
            browser_artwork: HashMap::new(),
            row_covers: HashMap::new(),
            jump_popup: None,
            jump_turn: None,
            playlist_highlight: None,
            playlist_send_after: None,
            rotary_browse: false,
            direct_browse: false,
            system_one_browse: true,
            folder_step_in_flight: None,
            leaving_library_count: None,
            library_count_before_title: false,
            opening_playlist: false,
            entered_folder_side: None,
            library_settle_until: None,
            library_wait_started: None,
            library_wait_nudged_at: None,
            empty_list_since: None,
            jump_browse: false,
            jump_rows_wait: None,
            lagging_since: None,
            opening_queued: false,
            loading_track_since: None,
            frame_marker: None,
            marker_side: None,
            detail_positions: [None; 4],
            track_comments: TrackComments::default(),
            looper_screens: [None; 2],
            looper_volumes: [None; 8],
            looper_playing: [0; 8],
            looper_pack: None,
            looper_ghosts: [None; 8],
            looper_pack_list: Vec::new(),
            looper_pack_picker: [None; 2],
            looper_images: HashMap::new(),
            performer_grids: std::array::from_fn(|_| None),
            file_overviews: std::array::from_fn(|_| None),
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
        self.jump_popup = None;
        self.jump_turn = None;
        self.playlist_highlight = None;
        self.folder_step_in_flight = None;
        self.library.rows.clear();
        self.row_covers.clear();
    }

    /// Sets a deck's cover from an encoded picture (JPEG/PNG), e.g. one embedded in the file.
    pub fn set_deck_cover(&mut self, index: usize, bytes: &[u8]) {
        self.deck_covers[index] = Image::from_encoded(Data::new_copy(bytes));
    }

    /// Keeps a Looper pack's picture (JPEG/PNG), shrunk to the size the screens draw it.
    pub fn set_looper_image(&mut self, id: &str, bytes: &[u8]) {
        if self.looper_images.contains_key(id) {
            return;
        }
        const SIZE: i32 = 64;
        let Some(image) = Image::from_encoded(Data::new_copy(bytes)) else {
            return;
        };
        let Ok(mut surface) = SkiaGpuContext::cpu().create_surface(SIZE, SIZE) else {
            return;
        };
        surface.canvas().clear(Color::TRANSPARENT);
        draw_cover(surface.canvas(), &image, Rect::from_wh(SIZE as f32, SIZE as f32));
        self.looper_images.insert(id.to_string(), surface.image_snapshot());
    }

    /// Forgets a pack's picture, e.g. after Looper Pack Maker replaced it.
    pub fn forget_looper_image(&mut self, id: &str) {
        self.looper_images.remove(id);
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
            // djay only repeats the count when it changes. Rows without a count after asking
            // again mean the count is still the old one, so the wait must end here too.
            if self.library_wait_nudged_at.is_some()
                && update.row_count.is_none()
                && !update.rows.is_empty()
            {
                update.row_count = old_count;
            }
            // Once the bridge has asked djay to send the list again, accept what it sends
            // even with the same title and count (e.g. a folder with as many items as the
            // list before it), instead of waiting for a change that never comes.
            let asked_again = self.library_wait_nudged_at.is_some() && update.row_count.is_some();
            if !asked_again
                && !title_changed
                && !update
                    .row_count
                    .is_some_and(|count| Some(count) != old_count)
            {
                return;
            }
            self.leaving_library_count = None;
            self.library_wait_started = None;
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
        if list_changed
            || update
                .selected
                .is_some_and(|row| Some(row) != self.library.selected)
        {
            self.jump_popup = None;
            self.jump_turn = None;
        }
        if list_changed {
            self.folder_step_in_flight = None;
            self.playlist_highlight = None;
        } else if let Some(row) = update.selected
            && let Some(FolderStep {
                expected, sent_at, ..
            }) = self.folder_step_in_flight
        {
            let between = self.library.selected.is_some_and(|previous| {
                (previous.min(expected)..=previous.max(expected)).contains(&row)
            });
            if row == expected {
                tracing::debug!(target:"s8_browse", row, elapsed_ms=sent_at.elapsed().as_millis(), "Folder move confirmed");
                self.folder_step_in_flight = None;
            } else if !between || self.pending_native_row().is_some() {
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
        if self.library.row_count == Some(0) {
            self.empty_list_since.get_or_insert_with(Instant::now);
        } else {
            self.empty_list_since = None;
        }
    }

    /// What the browser is waiting for djay to do, and for how long. Short waits stay quiet.
    pub(crate) fn browser_wait(&self) -> Option<(&'static str, Option<Duration>)> {
        const QUIET: Duration = Duration::from_millis(700);
        const LONGEST: Duration = Duration::from_secs(30);
        let since = |at: Option<Instant>| {
            at.map(|at| at.elapsed())
                .filter(|elapsed| (QUIET..LONGEST).contains(elapsed))
        };
        if let Some(elapsed) = since(self.loading_track_since) {
            return Some(("DJAY IS LOADING THE TRACK", Some(elapsed)));
        }
        if self.library_navigation_pending() || self.empty_list_may_be_loading() {
            let elapsed = since(self.library_wait_started.or(self.empty_list_since))?;
            return Some(("DJAY IS OPENING THE LIST", Some(elapsed)));
        }
        if self.library.row_count.is_none() && self.library.title.is_empty() {
            return Some(("WAITING FOR DJAY", None));
        }
        let behind = self
            .playlist_highlight
            .is_some_and(|row| self.library.selected != Some(row));
        let elapsed = since(self.lagging_since).filter(|_| behind)?;
        Some(if self.opening_queued {
            ("DJAY IS CATCHING UP, THEN IT OPENS", Some(elapsed))
        } else {
            ("DJAY IS CATCHING UP", Some(elapsed))
        })
    }

    /// Zero rows normally means an empty folder. Ask djay again for a moment in case the list
    /// was still loading, then show it as empty.
    fn empty_list_may_be_loading(&self) -> bool {
        self.library.row_count == Some(0)
            && self
                .empty_list_since
                .is_some_and(|since| since.elapsed() < Duration::from_secs(3))
    }

    pub fn enter_library_item(&mut self, side: usize, kind: &str) {
        self.await_library_navigation(kind == "Playlist");
        // djay also labels playlist containers as Playlist. Decide whether
        // to focus the first child only after the new list has arrived.
        self.entered_folder_side = Some(side);
    }

    // djay can advertise the first child as row zero while its desktop
    // selection is still on the parent. Moving focus onto that child does
    // not change the reported index, so never wait for row one here.
    pub fn take_folder_focus(&mut self) -> Option<usize> {
        let side = self.entered_folder_side?;
        if !self.browser_screens[side] {
            self.entered_folder_side = None;
            return None;
        }
        if self.library_navigation_pending() {
            return None;
        }
        let count = self.library.row_count?;
        if self.empty_list_may_be_loading() {
            return None;
        }
        if count == 0 || self.library.selected.is_some_and(|id| id != 0) || self.has_track_list() {
            self.entered_folder_side = None;
            return None;
        }
        let selected = self.library.selected?;
        let first = self.library.row(selected)?;
        let needs_focus =
            first.kind == "Playlist" && !self.library.is_current_folder_header(selected);
        self.entered_folder_side = None;
        needs_focus.then_some(side)
    }

    pub fn await_library_navigation(&mut self, opening_playlist: bool) {
        self.jump_popup = None;
        self.jump_turn = None;
        self.entered_folder_side = None;
        self.playlist_send_after = None;
        self.browser_sort_menu = [false; 2];
        self.playlist_highlight = None;
        self.folder_step_in_flight = None;
        if self.leaving_library_count.is_none() {
            self.leaving_library_count = Some(self.library.row_count);
            self.library_wait_started = Some(Instant::now());
            self.library_wait_nudged_at = None;
        }
        self.empty_list_since = None;
        self.library_settle_until = None;
        self.library_count_before_title = false;
        self.opening_playlist = opening_playlist;
        self.library.row_count = None;
        self.library.selected = None;
        self.library.rows.clear();
        self.row_covers.clear();
    }

    fn browsing_playlists(&self) -> bool {
        !self.has_track_list() && self.library.rows.iter().any(|row| row.kind == "Playlist")
    }

    pub fn flush_playlist_scroll(&mut self) {
        self.playlist_send_after = None;
    }

    pub fn advance_playlist_highlight(&mut self, steps: i32) -> u32 {
        self.jump_popup = None;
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
        // Let rapid turns and reversals settle locally before moving djay.
        if !self.direct_browse && (self.browsing_playlists() || self.rotary_browse) {
            let now = Instant::now();
            // Combine a continuous gesture into one relative move. Browse
            // presses flush the delay immediately.
            let delay_ms = if self.jump_browse && self.browsing_playlists() {
                // Move djay once the knob rests, not to every playlist on the way. The
                // highlight on the screen follows the knob meanwhile.
                200
            } else if self.rotary_browse || self.system_one_browse {
                65
            } else {
                85
            };
            self.playlist_send_after = Some(now + Duration::from_millis(delay_ms));
        }
        self.playlist_highlight = Some(next);
        self.lagging_since = Some(Instant::now());
        selected.abs_diff(next)
    }

    pub fn browser_highlight(&self) -> Option<u32> {
        let visible = self.playlist_highlight.or(self.library.selected);
        visible.filter(|&row| !self.library.is_current_folder_header(row))
    }

    pub fn next_folder_scroll(&mut self) -> Option<i32> {
        self.folder_scroll_at(Instant::now())
    }

    pub fn pending_native_row(&self) -> Option<u32> {
        let step = self.folder_step_in_flight.as_ref()?;
        step.native.then_some(step.expected)
    }

    pub fn pending_jump_from(&self) -> Option<u32> {
        self.folder_step_in_flight.as_ref()?.jump_from
    }

    pub fn use_rotary_for_pending_step(&self) -> bool {
        self.rotary_browse
            && self
                .folder_step_in_flight
                .as_ref()
                .is_some_and(|step| !step.edge_step)
    }

    pub fn folder_confirmed(&self, row: u32) -> bool {
        self.entered_folder_side.is_none()
            && self.folder_step_in_flight.is_none()
            && self.playlist_highlight.is_none_or(|target| target == row)
            && self.browser_highlight() == Some(row)
            && self.library.selected == Some(row)
    }

    fn folder_scroll_at(&mut self, now: Instant) -> Option<i32> {
        if self.library_navigation_pending() {
            return None;
        }
        if self.entered_folder_side.is_some() {
            return None;
        }
        // Relative moves are additive. djay queues them even when feedback
        // pauses for seconds, so elapsed time never authorises a resend.
        if let Some(step) = &self.folder_step_in_flight {
            // djay applies SetLibraryCurrentRow without echoing it. Allow a
            // short window for contrary feedback before releasing a queued click.
            if let Some(row) = self.pending_native_row() {
                if now.saturating_duration_since(step.sent_at) >= Duration::from_millis(150) {
                    tracing::debug!(target:"s8_browse", row, "Keeping SYSTEM ONE row without echo");
                    self.library.selected = Some(row);
                    if self.playlist_highlight == Some(row) {
                        self.playlist_highlight = None;
                    }
                    self.folder_step_in_flight = None;
                }
                return None;
            }
            if step.jump_from.is_some()
                && now.saturating_duration_since(step.sent_at) >= JUMP_TIMEOUT
            {
                // Direct selections can silence djay's feedback. Stop using them and let the
                // next turn ask djay where it is instead of guessing the row.
                tracing::debug!(target:"s8_browse", row = step.expected, "No answer to a playlist jump; back to single steps");
                self.jump_browse = false;
                self.folder_step_in_flight = None;
                self.playlist_highlight = None;
                self.library.selected = None;
            }
            return None;
        }
        if self.has_track_list() {
            return None;
        }
        let batch_ready = !self.system_one_browse
            && self.rotary_browse
            && self
                .library
                .selected
                .zip(self.playlist_highlight)
                .is_some_and(|(current, target)| current.abs_diff(target) >= ROTARY_BATCH);
        if !batch_ready && self.playlist_send_after.is_some_and(|until| now < until) {
            return None;
        }
        self.flush_playlist_scroll();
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

        if self.jump_browse && self.browsing_playlists() && current.abs_diff(target) >= JUMP_ROWS {
            let landing = target.checked_add_signed(-direction)?;
            let known = [current, landing, target]
                .iter()
                .all(|&row| self.library.row(row).is_some());
            if known {
                self.jump_rows_wait = None;
                self.folder_step_in_flight = Some(FolderStep {
                    edge_step: true,
                    native: false,
                    jump_from: Some(landing),
                    sent_at: now,
                    expected: target,
                });
                return Some(direction);
            }
            // The rows around the target were just requested. Give them a moment.
            let since = *self.jump_rows_wait.get_or_insert(now);
            if now.saturating_duration_since(since) < Duration::from_secs(1) {
                return None;
            }
        }
        self.jump_rows_wait = None;

        // Native row indexes can address edges and single steps exactly.
        if self.system_one_browse
            && !self.jump_browse
            && self.browsing_playlists()
            && self.library.rows.len() as u64 == count
            && first == 0
            && u64::from(last) + 1 == count
            && self
                .library
                .rows
                .iter()
                .enumerate()
                .all(|(index, row)| row.id as usize == index && row.kind == "Playlist")
        {
            self.folder_step_in_flight = Some(FolderStep {
                edge_step: false,
                native: true,
                jump_from: None,
                sent_at: now,
                expected: target,
            });
            return Some(direction * i32::try_from(target.abs_diff(current)).unwrap_or(i32::MAX));
        }

        // Stop a batch before the edge zone, then confirm each remaining
        // step individually. Include headers discovered after the turn.
        let distance_to_edge = if direction > 0 {
            last.saturating_sub(current)
        } else {
            current.saturating_sub(first)
        };
        let (guard, max_batch) = if self.direct_browse {
            // Send the next button press immediately after the previous
            // selection arrives. Never queue multiple relative moves.
            (0, 1)
        } else if self.rotary_browse {
            (4, ROTARY_BATCH)
        } else {
            (3, 8)
        };
        let edge_step = distance_to_edge <= guard;
        let limit = current
            .abs_diff(target)
            .min(distance_to_edge.saturating_sub(guard).clamp(1, max_batch));
        let count = (1..=limit)
            .map_while(|step| current.checked_add_signed(direction * step as i32))
            .take_while(|&row| (first..=last).contains(&row) && self.library.row(row).is_some())
            .count() as i32;
        if count == 0 {
            return None;
        }
        let steps = count * direction;
        self.folder_step_in_flight = Some(FolderStep {
            edge_step,
            native: false,
            jump_from: None,
            sent_at: now,
            expected: current.checked_add_signed(steps)?,
        });
        Some(steps)
    }

    /// The list is on screen but djay has not said which row is selected. It can stop
    /// reporting the selection after SetLibraryCurrentRow.
    pub fn selection_unknown(&self) -> bool {
        !self.library_navigation_pending()
            && self.library.row_count.is_some_and(|count| count > 0)
            && self.library.selected.is_none()
            && self.playlist_highlight.is_none()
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

    /// What to do while "Opening list…" has waited too long for djay.
    pub fn library_wait_action(&mut self) -> Option<LibraryWait> {
        if self.library_wait_started.is_none() && self.empty_list_may_be_loading() {
            let since = self.empty_list_since?;
            let last = self.library_wait_nudged_at.map_or(since, |at| at.max(since));
            if last.elapsed() < Duration::from_secs(1) {
                return None;
            }
            self.library_wait_nudged_at = Some(Instant::now());
            return Some(LibraryWait::AskAgain);
        }
        let started = self.library_wait_started?;
        // Ask djay to send the opened list again every 2 seconds while it is slow.
        // The bridge keeps waiting (Back still works) instead of showing an empty list.
        if self
            .library_wait_nudged_at
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(2))
            && started.elapsed() >= Duration::from_millis(1200)
        {
            self.library_wait_nudged_at = Some(Instant::now());
            return Some(LibraryWait::AskAgain);
        }
        None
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

    /// Draws screens `first..first + count` side by side on one canvas.
    pub fn render(&self, canvas: &Canvas, first: usize, count: usize) {
        let highlighted_row = self.browser_highlight();
        canvas.clear(Color::from_rgb(8, 11, 14));
        for position in 0..count {
            let i = first + position;
            let x = position as f32 * SCREEN_W;
            canvas.save();
            canvas.translate((x, 0.0));
            canvas.clip_rect(Rect::from_wh(SCREEN_W, SCREEN_H), None, None);
            if self.browser_screens[i] {
                if self.library_navigation_pending() || self.empty_list_may_be_loading() {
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
                    if let Some(label) = self.jump_popup_label(i, Instant::now()) {
                        let unit = (self.browser_sort.kind == 1).then_some("BPM");
                        draw_value_overlay(canvas, label, unit);
                    } else if self.browser_sort_menu[i] {
                        draw_browser_sort(canvas, self.browser_sort);
                    }
                }
                if let Some((label, elapsed)) = self.browser_wait() {
                    draw_browser_wait(canvas, label, elapsed);
                }
                if self.load_warnings[i] {
                    draw_load_warning(canvas);
                }
            } else if let Some(page) = self.looper_screens[i] {
                draw_looper(
                    canvas,
                    i,
                    page,
                    &self.looper_volumes,
                    &self.looper_ghosts,
                    &self.looper_playing,
                    self.looper_pack.as_deref(),
                    self.looper_pack
                        .as_ref()
                        .and_then(|pack| self.looper_images.get(&pack.id)),
                );
                if let Some(selected) = self.looper_pack_picker[i] {
                    draw_pack_picker(
                        canvas,
                        &self.looper_pack_list,
                        selected,
                        self.looper_pack.as_deref(),
                        &self.looper_images,
                    );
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
                    self.waveform_style,
                    self.detail_positions[index],
                    comment,
                    self.performer_grids[index]
                        .as_ref()
                        .filter(|grid| deck.title.as_deref() == Some(grid.title.as_str()))
                        .map(|grid| grid.as_ref()),
                    self.file_overviews[index]
                        .as_ref()
                        .filter(|(title, _)| deck.title.as_deref() == Some(title.as_str()))
                        .map(|(_, wave)| wave.as_ref()),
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
                                    let tenths = (bpm * 10.0).round() - (initial * 10.0).round();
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
                    draw_value_overlay(canvas, label.as_deref().unwrap_or("—"), offset.as_deref());
                } else if self.loop_overlays[i] {
                    // djay's loop label comes with SYSTEM ONE telemetry (decks A/B with a
                    // track). Decks C/D get it from the PERFORMER loop; otherwise show a dash
                    // so touching the knob always answers.
                    let label = deck
                        .loop_label
                        .clone()
                        .filter(|label| !label.is_empty())
                        .or_else(|| performer_loop_label(&self.performer_decks[index]))
                        .unwrap_or_else(|| "Loop —".into());
                    draw_value_overlay(canvas, &label, None);
                }
            }
            if let Some(id) = self.frame_marker
                && self.marker_side.is_none_or(|side| side == i)
            {
                // Matching IDs let a high-speed camera reveal skipped or split frames.
                for y in [0.0, SCREEN_H - 42.0] {
                    fill(canvas, 0.0, y, 90.0, 42.0, Color::BLACK);
                    text(
                        canvas,
                        &format!("{id:03}"),
                        5.0,
                        y + 34.0,
                        36.0,
                        Color::WHITE,
                    );
                }
            }
            canvas.restore();
        }
    }

    pub fn draw(
        &self,
        views: &mut ControllerScreens,
        encdr: &encdr::Encdr,
        backlog_limit: usize,
    ) -> Result<(), String> {
        let render =
            |canvas: &Canvas, first: usize, count: usize| self.render(canvas, first, count);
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

    fn open_test_folder(selected: u32, kind: &str) -> ScreenState {
        let mut screen = ScreenState::default();
        screen.browser_screens[1] = true;
        screen.enter_library_item(1, kind);
        screen.update_library(LibraryUpdate {
            title: Some("Disco".into()),
            row_count: Some(3),
            selected: Some(selected),
            rows: (0..3)
                .map(|id| crate::telemetry::LibraryRow {
                    id,
                    kind: "Playlist".into(),
                    title: format!("List {id}"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        screen.library_settle_until = Some(Instant::now());
        screen
    }

    #[test]
    fn folder_focus_is_one_shot_and_does_not_consume_the_first_turn() {
        let mut screen = open_test_folder(0, "Folder");
        assert_eq!(screen.browser_highlight(), Some(0));
        assert_eq!(screen.take_folder_focus(), Some(1));
        assert_eq!(screen.take_folder_focus(), None);
        assert!(screen.folder_confirmed(0));
        for row in [1, 2] {
            screen.advance_playlist_highlight(1);
            screen.flush_playlist_scroll();
            assert_eq!(screen.next_folder_scroll(), Some(1));
            screen.update_library(LibraryUpdate {
                selected: Some(row),
                ..Default::default()
            });
            assert!(screen.folder_confirmed(row));
        }
        assert_eq!(screen.next_folder_scroll(), None);
    }

    #[test]
    fn playlist_container_focus_precedes_three_right_encoder_steps() {
        let mut screen = ScreenState {
            system_one_browse: false,
            rotary_browse: true,
            ..Default::default()
        };
        screen.browser_screens[1] = true;
        screen.library.selected = Some(6);
        screen.enter_library_item(1, "Playlist");
        for update in [
            LibraryUpdate {
                title: Some("Nested".into()),
                ..Default::default()
            },
            LibraryUpdate {
                row_count: Some(8),
                ..Default::default()
            },
            LibraryUpdate {
                selected: Some(0),
                ..Default::default()
            },
        ] {
            screen.update_library(update);
            assert_eq!(screen.take_folder_focus(), None);
        }
        screen.update_library(LibraryUpdate {
            rows: (0..8)
                .map(|id| crate::telemetry::LibraryRow {
                    id,
                    kind: "Playlist".into(),
                    title: format!("Child {id}"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        assert_eq!(screen.take_folder_focus(), Some(1));
        for row in 0..=3 {
            // The initial Down only transfers focus. djay repeats row zero.
            screen.update_library(LibraryUpdate {
                selected: Some(row),
                ..Default::default()
            });
            assert_eq!(screen.take_folder_focus(), None);
            assert!(screen.folder_confirmed(row));
            if row < 3 {
                assert_eq!(screen.advance_playlist_highlight(1), 1);
                assert_eq!(
                    screen.folder_scroll_at(screen.playlist_send_after.unwrap()),
                    Some(1)
                );
                assert_eq!(screen.next_folder_scroll(), None);
            }
        }
    }

    #[test]
    fn no_extra_down_on_back_tracks_headers_or_existing_child_selection() {
        assert_eq!(open_test_folder(1, "Folder").take_folder_focus(), None);
        let mut tracks = open_test_folder(0, "Playlist");
        for item in &mut tracks.library.rows {
            item.kind = "Track".into();
        }
        assert_eq!(tracks.take_folder_focus(), None);
        assert!(tracks.has_track_list());
        let mut screen = open_test_folder(0, "Folder");
        screen.library.rows[0].title = "Disco".into();
        assert_eq!(screen.take_folder_focus(), None);
        let mut screen = open_test_folder(0, "Folder");
        screen.library.rows[0].kind = "Track".into();
        assert_eq!(screen.take_folder_focus(), None);
        let mut screen = open_test_folder(0, "Folder");
        screen.await_library_navigation(false);
        assert_eq!(screen.take_folder_focus(), None);
    }

    #[test]
    fn stalled_folder_recovers_and_never_opens_an_unconfirmed_row() {
        let mut screen = ScreenState::default();
        screen.update_library(LibraryUpdate {
            title: Some("Playlists".into()),
            row_count: Some(10),
            selected: Some(0),
            rows: (0..10)
                .map(|id| crate::telemetry::LibraryRow {
                    id,
                    kind: "Folder".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        screen.advance_playlist_highlight(4);
        assert_eq!(screen.folder_scroll_at(start), Some(4));
        screen.update_library(LibraryUpdate {
            selected: Some(1),
            ..Default::default()
        });
        assert!(!screen.folder_confirmed(1));
        assert_eq!(screen.folder_scroll_at(at(499)), None);
        assert_eq!(screen.folder_scroll_at(at(5000)), None);
        assert_eq!(screen.browser_highlight(), Some(4));
        screen.update_library(LibraryUpdate {
            selected: Some(4),
            ..Default::default()
        });
        assert!(screen.folder_confirmed(4));
    }

    fn rotary_list() -> ScreenState {
        let mut screen = ScreenState {
            system_one_browse: false,
            rotary_browse: true,
            ..Default::default()
        };
        screen.update_library(LibraryUpdate {
            row_count: Some(24),
            selected: Some(1),
            rows: (0..24)
                .map(|id| crate::telemetry::LibraryRow {
                    id,
                    kind: "Playlist".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        screen
    }

    #[test]
    fn delayed_playlist_feedback_never_duplicates_the_25_step_turn() {
        let mut screen = ScreenState {
            system_one_browse: false,
            rotary_browse: true,
            ..Default::default()
        };
        screen.update_library(LibraryUpdate {
            row_count: Some(50),
            selected: Some(0),
            rows: (0..50)
                .map(|id| crate::telemetry::LibraryRow {
                    id,
                    kind: "Playlist".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        // Milliseconds after the first send from the S8 trace, including a 1.403 s gap.
        let replies = [
            7, 158, 309, 460, 1714, 1915, 2066, 2318, 3521, 4023, 4175, 4326, 4477, 5631, 5782,
            5933, 6085, 7488, 7640, 7791, 7942, 8995, 9147, 9298, 9449,
        ];
        screen.advance_playlist_highlight(4);
        let start = screen.playlist_send_after.unwrap();
        let mut total = screen.folder_scroll_at(start).unwrap();
        screen.advance_playlist_highlight(21);
        let mut confirmed = 0;
        for ms in 1..=12000 {
            if replies.get(confirmed) == Some(&ms) {
                confirmed += 1;
                screen.update_library(LibraryUpdate {
                    selected: Some(confirmed as u32),
                    ..Default::default()
                });
            }
            if let Some(steps) = screen.folder_scroll_at(start + Duration::from_millis(ms)) {
                assert_eq!(total, confirmed as i32);
                total += steps;
            }
            assert_eq!(screen.browser_highlight(), Some(25));
            assert_eq!(screen.folder_confirmed(25), confirmed == 25);
        }
        assert_eq!(total, 25);
    }

    #[test]
    fn reverse_during_silence_waits_for_the_original_move() {
        let mut screen = rotary_list();
        screen.advance_playlist_highlight(4);
        let start = screen.playlist_send_after.unwrap();
        assert_eq!(screen.folder_scroll_at(start), Some(4));
        screen.advance_playlist_highlight(-2);
        screen.flush_playlist_scroll();
        assert_eq!(
            screen.folder_scroll_at(start + Duration::from_secs(10)),
            None
        );
        screen.update_library(LibraryUpdate {
            selected: Some(5),
            ..Default::default()
        });
        // The first four rows use single-step edge protection.
        for row in [4, 3] {
            assert_eq!(screen.next_folder_scroll(), Some(-1));
            screen.update_library(LibraryUpdate {
                selected: Some(row),
                ..Default::default()
            });
        }
        assert!(screen.folder_confirmed(3));
        assert_eq!(screen.next_folder_scroll(), None);
    }

    #[test]
    fn short_rotary_turns_coalesce_reversals_before_sending() {
        let mut screen = rotary_list();
        screen.advance_playlist_highlight(3);
        screen.advance_playlist_highlight(-1);
        let ready = screen.playlist_send_after.unwrap();
        assert_eq!(
            screen.folder_scroll_at(ready - Duration::from_millis(1)),
            None
        );
        assert_eq!(screen.folder_scroll_at(ready), Some(2));
        assert_eq!(
            screen.folder_scroll_at(ready + Duration::from_secs(8)),
            None
        );
        screen.update_library(LibraryUpdate {
            selected: Some(3),
            ..Default::default()
        });
        assert!(screen.folder_confirmed(3));
    }

    #[test]
    fn default_playlist_scroll_stays_on_row_twenty_without_an_echo() {
        let mut screen = ScreenState::default();
        screen.update_library(LibraryUpdate {
            row_count: Some(50),
            selected: Some(0),
            rows: (0..50)
                .map(|id| crate::telemetry::LibraryRow {
                    id,
                    kind: "Playlist".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        for _ in 0..20 {
            screen.advance_playlist_highlight(1);
        }
        let ready = screen.playlist_send_after.unwrap();
        assert_eq!(screen.folder_scroll_at(ready), Some(20));
        assert_eq!(screen.pending_native_row(), Some(20));
        assert_eq!(
            screen.folder_scroll_at(ready + Duration::from_millis(150)),
            None
        );
        assert_eq!(
            screen.folder_scroll_at(ready + Duration::from_secs(4)),
            None
        );
        assert!(screen.folder_confirmed(20));
        screen.advance_playlist_highlight(-20);
        screen.flush_playlist_scroll();
        assert_eq!(screen.next_folder_scroll(), Some(-20));
        assert_eq!(screen.pending_native_row(), Some(0));
    }

    #[test]
    fn native_selection_handles_small_and_large_playlist_lists() {
        for count in [2u32, 8, 11, 129, 300] {
            let mut screen = ScreenState::default();
            screen.update_library(LibraryUpdate {
                row_count: Some(count.into()),
                selected: Some(0),
                rows: (0..count)
                    .map(|id| crate::telemetry::LibraryRow {
                        id,
                        kind: "Playlist".into(),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            });
            let last = count - 1;
            for (steps, target) in [(last as i32, last), (-(last as i32), 0)] {
                screen.advance_playlist_highlight(steps);
                screen.flush_playlist_scroll();
                assert_eq!(screen.next_folder_scroll(), Some(steps));
                assert_eq!(screen.pending_native_row(), Some(target));
                screen.update_library(LibraryUpdate {
                    selected: Some(target),
                    ..Default::default()
                });
                assert!(screen.folder_confirmed(target));
            }
        }
    }

    #[test]
    fn a_list_reported_empty_is_asked_for_again_until_its_rows_arrive() {
        let mut screen = ScreenState::default();
        screen.library.title = "Playlists".into();
        screen.library.row_count = Some(190);
        screen.await_library_navigation(true);
        screen.update_library(LibraryUpdate {
            title: Some("Apple Music list".into()),
            row_count: Some(0),
            selected: Some(0),
            ..Default::default()
        });
        assert!(screen.empty_list_may_be_loading());
        assert!(screen.library_wait_action().is_none());
        let ago = |secs| Instant::now().checked_sub(Duration::from_secs(secs));
        screen.empty_list_since = ago(2);
        assert!(screen.library_wait_action().is_some());
        assert!(screen.library_wait_action().is_none());
        // Repeated empty reports do not restart the wait, which ends after 3 seconds.
        screen.empty_list_since = ago(4);
        screen.update_library(LibraryUpdate {
            selected: Some(0),
            ..Default::default()
        });
        assert!(!screen.empty_list_may_be_loading());
        screen.update_library(LibraryUpdate {
            row_count: Some(21),
            ..Default::default()
        });
        assert!(screen.empty_list_since.is_none());
    }

    fn long_list(jump_browse: bool) -> ScreenState {
        let mut screen = ScreenState {
            jump_browse,
            ..Default::default()
        };
        screen.update_library(LibraryUpdate {
            row_count: Some(190),
            selected: Some(16),
            rows: (0..100)
                .map(|id| crate::telemetry::LibraryRow {
                    id,
                    kind: "Playlist".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        screen
    }

    #[test]
    fn a_long_turn_jumps_next_to_the_target_and_takes_one_step() {
        let mut screen = long_list(true);
        for (steps, landing, target) in [(79, 94, 95), (-75, 21, 20)] {
            screen.advance_playlist_highlight(steps);
            screen.flush_playlist_scroll();
            assert_eq!(screen.next_folder_scroll(), Some(steps.signum()));
            assert_eq!(screen.pending_jump_from(), Some(landing));
            assert_eq!(screen.pending_native_row(), None);
            // djay may report the landing row before the target.
            for row in [landing, target] {
                assert!(!screen.folder_confirmed(target));
                screen.update_library(LibraryUpdate {
                    selected: Some(row),
                    ..Default::default()
                });
            }
            assert!(screen.folder_confirmed(target));
        }
        // Short turns keep using the buttons only.
        screen.advance_playlist_highlight(2);
        screen.flush_playlist_scroll();
        assert_eq!(screen.next_folder_scroll(), Some(2));
        assert_eq!(screen.pending_jump_from(), None);
    }

    #[test]
    fn a_jump_without_an_answer_goes_back_to_single_steps() {
        let mut screen = long_list(true);
        screen.advance_playlist_highlight(20);
        screen.flush_playlist_scroll();
        let now = Instant::now();
        assert_eq!(screen.folder_scroll_at(now), Some(1));
        assert_eq!(screen.folder_scroll_at(now + Duration::from_secs(14)), None);
        assert!(screen.pending_jump_from().is_some());
        assert_eq!(screen.folder_scroll_at(now + JUMP_TIMEOUT), None);
        assert!(!screen.jump_browse);
        assert!(screen.selection_unknown());
    }

    #[test]
    fn a_jump_waits_briefly_for_rows_that_have_not_arrived() {
        let mut screen = long_list(true);
        screen.advance_playlist_highlight(120);
        screen.flush_playlist_scroll();
        let now = Instant::now();
        assert_eq!(screen.folder_scroll_at(now), None);
        assert_eq!(screen.folder_scroll_at(now + Duration::from_secs(1)), Some(8));
        assert_eq!(screen.pending_jump_from(), None);
    }

    #[test]
    fn browser_says_what_it_waits_for_until_djay_catches_up() {
        let screen = ScreenState::default();
        assert_eq!(screen.browser_wait(), Some(("WAITING FOR DJAY", None)));
        let mut screen = long_list(true);
        assert!(screen.browser_wait().is_none());
        screen.advance_playlist_highlight(5);
        assert!(screen.browser_wait().is_none());
        let ago = |secs| Instant::now().checked_sub(Duration::from_secs(secs));
        screen.lagging_since = ago(2);
        assert_eq!(screen.browser_wait().unwrap().0, "DJAY IS CATCHING UP");
        screen.opening_queued = true;
        assert_eq!(
            screen.browser_wait().unwrap().0,
            "DJAY IS CATCHING UP, THEN IT OPENS"
        );
        screen.update_library(LibraryUpdate {
            selected: Some(21),
            ..Default::default()
        });
        assert!(screen.browser_wait().is_none());
        screen.await_library_navigation(true);
        screen.library_wait_started = ago(1);
        assert_eq!(screen.browser_wait().unwrap().0, "DJAY IS OPENING THE LIST");
        screen.loading_track_since = ago(1);
        assert_eq!(screen.browser_wait().unwrap().0, "DJAY IS LOADING THE TRACK");
        screen.loading_track_since = ago(31);
        assert_eq!(screen.browser_wait().unwrap().0, "DJAY IS OPENING THE LIST");
    }

    #[test]
    fn rows_without_a_count_end_the_wait_once_djay_was_asked_again() {
        let mut screen = ScreenState::default();
        screen.library.title = "Playlists".into();
        screen.library.row_count = Some(190);
        screen.await_library_navigation(true);
        let rows = || LibraryUpdate {
            rows: vec![crate::telemetry::LibraryRow {
                kind: "Playlist".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        screen.update_library(rows());
        assert!(screen.library_navigation_pending());
        screen.library_wait_nudged_at = Some(Instant::now());
        screen.update_library(rows());
        assert!(!screen.library_navigation_pending());
        assert_eq!(screen.library.row_count, Some(190));
        assert!(screen.selection_unknown());
        screen.update_library(LibraryUpdate {
            selected: Some(4),
            ..Default::default()
        });
        assert!(!screen.selection_unknown());
    }

    #[test]
    fn default_uses_relative_steps_for_incomplete_playlist_cache() {
        let mut screen = ScreenState::default();
        screen.library = rotary_list().library;
        screen.library.rows.pop();
        screen.advance_playlist_highlight(12);
        screen.flush_playlist_scroll();
        assert_eq!(screen.next_folder_scroll(), Some(8));
        assert_eq!(screen.pending_native_row(), None);
        assert!(!screen.use_rotary_for_pending_step());
    }

    #[test]
    fn native_request_keeps_unacknowledged_row_and_accepts_desktop_changes() {
        let mut screen = ScreenState::default();
        screen.library = rotary_list().library;
        screen.advance_playlist_highlight(12);
        let ready = screen.playlist_send_after.unwrap();
        assert_eq!(screen.folder_scroll_at(ready), Some(12));
        assert_eq!(screen.pending_native_row(), Some(13));
        screen.update_library(LibraryUpdate {
            selected: Some(13),
            ..Default::default()
        });
        assert!(screen.folder_confirmed(13));
        screen.advance_playlist_highlight(-8);
        let ready = screen.playlist_send_after.unwrap();
        assert_eq!(screen.folder_scroll_at(ready), Some(-8));
        assert_eq!(
            screen.folder_scroll_at(ready + Duration::from_secs(3)),
            None
        );
        assert!(screen.folder_confirmed(5));
        assert_eq!(screen.next_folder_scroll(), None);
        screen.advance_playlist_highlight(1);
        let ready = screen.playlist_send_after.unwrap();
        assert_eq!(screen.folder_scroll_at(ready), Some(1));
        assert_eq!(screen.pending_native_row(), Some(6));
        screen.update_library(LibraryUpdate {
            selected: Some(5),
            ..Default::default()
        });
        assert!(screen.folder_confirmed(5));
    }

    #[test]
    fn native_scroll_preserves_new_turn_during_echo_window() {
        let mut screen = ScreenState::default();
        screen.library = rotary_list().library;
        screen.advance_playlist_highlight(22);
        let ready = screen.playlist_send_after.unwrap();
        assert_eq!(screen.folder_scroll_at(ready), Some(22));
        assert_eq!(screen.pending_native_row(), Some(23));
        screen.advance_playlist_highlight(-3);
        assert_eq!(
            screen.folder_scroll_at(ready + Duration::from_millis(151)),
            None
        );
        assert_eq!(screen.browser_highlight(), Some(20));
        assert_eq!(
            screen.folder_scroll_at(ready + Duration::from_millis(170)),
            Some(-3)
        );
    }

    #[test]
    fn direct_browse_moves_on_each_confirmation_without_waiting_or_repeating() {
        let mut screen = rotary_list();
        screen.rotary_browse = false;
        screen.direct_browse = true;
        let now = Instant::now();
        for (delta, direction, rows) in [
            (100, 1, (2..=23).collect::<Vec<_>>()),
            (-100, -1, (0..23).rev().collect()),
        ] {
            screen.advance_playlist_highlight(delta);
            for row in rows {
                assert_eq!(screen.folder_scroll_at(now), Some(direction));
                assert!(!screen.use_rotary_for_pending_step());
                assert_eq!(screen.folder_scroll_at(now + Duration::from_secs(10)), None);
                screen.update_library(LibraryUpdate {
                    selected: Some(row),
                    ..Default::default()
                });
            }
            assert_eq!(screen.folder_scroll_at(now), None);
        }
    }

    #[test]
    fn turn_of_22_rows_finishes_with_four_step_djay_limit() {
        let mut screen = ScreenState {
            system_one_browse: false,
            rotary_browse: true,
            ..Default::default()
        };
        screen.update_library(LibraryUpdate {
            row_count: Some(50),
            selected: Some(0),
            rows: (0..50)
                .map(|id| crate::telemetry::LibraryRow {
                    id,
                    kind: "Playlist".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        screen.advance_playlist_highlight(22);
        let mut now = screen.playlist_send_after.unwrap() - Duration::from_millis(30);
        let mut sent = Vec::new();
        for row in 0..=22 {
            if row > 0 {
                now += Duration::from_millis(151);
                screen.update_library(LibraryUpdate {
                    selected: Some(row),
                    ..Default::default()
                });
            }
            if let Some(steps) = screen.folder_scroll_at(now) {
                assert_eq!(sent.iter().sum::<i32>(), row as i32);
                sent.push(steps);
            }
            assert_eq!(screen.folder_scroll_at(now), None);
            assert_eq!(screen.browser_highlight(), Some(22));
        }
        assert_eq!(sent, [4, 4, 4, 4, 4, 2]);
        assert!(screen.folder_confirmed(22));
        assert_eq!(screen.folder_scroll_at(now + Duration::from_secs(14)), None);
    }

    #[test]
    fn rapid_turns_cannot_repeat_an_unconfirmed_edge_step() {
        for (start, dir, end) in [(18, 1, 23), (5, -1, 0)] {
            let mut screen = rotary_list();
            screen.library.selected = Some(start);
            screen.advance_playlist_highlight(dir * 100);
            screen.flush_playlist_scroll();
            let mut now = Instant::now();
            for offset in 1..=5 {
                assert_eq!(screen.folder_scroll_at(now), Some(dir));
                assert_eq!(screen.use_rotary_for_pending_step(), offset == 1);
                if offset > 1 {
                    now += Duration::from_secs(8);
                    screen.flush_playlist_scroll();
                    assert_eq!(screen.folder_scroll_at(now), None);
                }
                screen.update_library(LibraryUpdate {
                    selected: Some(start.checked_add_signed(dir * offset).unwrap()),
                    ..Default::default()
                });
            }
            assert!(screen.folder_confirmed(end));
            assert_eq!(screen.advance_playlist_highlight(dir * 50), 0);
            assert_eq!(screen.folder_scroll_at(now), None);
            assert_eq!(screen.advance_playlist_highlight(-dir), 1);
            screen.flush_playlist_scroll();
            assert_eq!(screen.folder_scroll_at(now), Some(-dir));
        }
    }

    #[test]
    fn header_arriving_after_turn_cannot_be_entered_by_a_batch() {
        let mut screen = rotary_list();
        screen.library.selected = Some(19);
        screen.library.title = "Parent".into();
        screen.advance_playlist_highlight(50);
        screen.library.rows[23].title = "Parent".into();
        screen.flush_playlist_scroll();
        for row in 20..=22 {
            assert_eq!(screen.next_folder_scroll(), Some(1));
            screen.update_library(LibraryUpdate {
                selected: Some(row),
                ..Default::default()
            });
        }
        assert_eq!(screen.next_folder_scroll(), None);
        assert_eq!(screen.browser_highlight(), Some(22));
    }

    #[test]
    fn fast_turn_from_29_to_49_follows_djay_at_151ms_intervals() {
        let mut screen = ScreenState {
            system_one_browse: false,
            rotary_browse: true,
            ..Default::default()
        };
        screen.update_library(LibraryUpdate {
            row_count: Some(50),
            selected: Some(29),
            rows: (0..50)
                .map(|id| crate::telemetry::LibraryRow {
                    id,
                    kind: "Playlist".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        screen.advance_playlist_highlight(5);
        let mut now = screen.playlist_send_after.unwrap();
        assert_eq!(screen.folder_scroll_at(now), Some(4));
        screen.advance_playlist_highlight(15);
        for row in 30..=49 {
            now += Duration::from_millis(151);
            assert_eq!(screen.folder_scroll_at(now), None);
            screen.update_library(LibraryUpdate {
                selected: Some(row),
                ..Default::default()
            });
            assert_eq!(screen.browser_highlight(), Some(49));
            let expected = if (45..49).contains(&row) {
                Some(1)
            } else if (row - 29) % 4 == 0 && row < 45 {
                Some(4)
            } else {
                None
            };
            assert_eq!(screen.folder_scroll_at(now), expected);
            assert_eq!(screen.folder_confirmed(49), row == 49);
        }
    }

    #[test]
    fn playlist_turns_coalesce_and_keep_the_target_during_slow_feedback() {
        let mut screen = ScreenState {
            system_one_browse: false,
            ..Default::default()
        };
        screen.update_library(LibraryUpdate {
            row_count: Some(20),
            selected: Some(2),
            rows: (0..20)
                .map(|id| crate::telemetry::LibraryRow {
                    id,
                    kind: "Playlist".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        assert_eq!(screen.advance_playlist_highlight(12), 12);
        assert_eq!(screen.browser_highlight(), Some(14));
        screen.advance_playlist_highlight(-2);
        let ready = screen.playlist_send_after.unwrap();
        assert_eq!(
            screen.folder_scroll_at(ready - Duration::from_millis(1)),
            None
        );
        assert_eq!(screen.folder_scroll_at(ready), Some(8));
        screen.update_library(LibraryUpdate {
            selected: Some(4),
            ..Default::default()
        });
        assert_eq!(screen.browser_highlight(), Some(12));
        assert!(!screen.folder_confirmed(4));
        assert_eq!(
            screen.folder_scroll_at(ready + Duration::from_millis(1500)),
            None
        );
        screen.update_library(LibraryUpdate {
            selected: Some(10),
            ..Default::default()
        });
        assert_eq!(
            screen.folder_scroll_at(ready + Duration::from_millis(1600)),
            Some(2)
        );
        screen.update_library(LibraryUpdate {
            selected: Some(12),
            ..Default::default()
        });
        assert!(screen.folder_confirmed(12));
        screen.advance_playlist_highlight(-3);
        screen.advance_playlist_highlight(3);
        assert_eq!(
            screen.folder_scroll_at(screen.playlist_send_after.unwrap()),
            None
        );
        assert!(screen.folder_confirmed(12));
    }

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
    fn relative_folder_scroll_waits_for_confirmation_and_discards_unexpected_moves() {
        let mut screen = ScreenState {
            system_one_browse: false,
            ..Default::default()
        };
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
        screen.flush_playlist_scroll();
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
