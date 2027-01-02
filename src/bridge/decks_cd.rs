//! Decks C/D details that the PERFORMER feed only partly sends: the track title (from the
//! highlighted library row or djay's play history) and the beat grid (from djay's analysis).
use super::*;
use crate::{beatgrid, cover_art, deck_history, file_waveform};
use std::sync::mpsc;

pub(super) struct DecksCdState {
    /// PERFORMER feed: highlighted library row (title, artist).
    highlighted_row: Option<(String, Option<String>)>,
    /// Decks whose title came from the feed, and decks waiting to take one.
    loaded_title: [bool; 4],
    title_pending: [bool; 4],
    /// Decks C/D whose title is still a guess: looked up in djay's play history until found.
    history_needed: [bool; 4],
    history_checked_at: [Option<Instant>; 4],
    history_tx: mpsc::Sender<(usize, f64, deck_history::HistoryTrack)>,
    history_rx: mpsc::Receiver<(usize, f64, deck_history::HistoryTrack)>,
    grid_requests: mpsc::Sender<beatgrid::Request>,
    grid_replies: mpsc::Receiver<(usize, std::sync::Arc<beatgrid::Grid>)>,
    grid_requested: [Option<String>; 4],
    /// When the analysis was last asked for and how many times: djay writes it (first the
    /// beats, then the waveform) some seconds after loading a track it had not analysed.
    grid_asked: [Option<(Instant, u8)>; 4],
    cover_requests: mpsc::Sender<cover_art::Request>,
    cover_replies: mpsc::Receiver<(usize, String, Vec<u8>)>,
    /// Title whose embedded cover was last asked for, per deck.
    cover_requested: [Option<String>; 4],
    wave_requests: mpsc::Sender<file_waveform::Request>,
    wave_replies: mpsc::Receiver<(usize, String, Option<file_waveform::FileWave>)>,
    /// When the track's file was not found, and how many times.
    wave_missing: [Option<(std::time::Instant, u8)>; 4],
    /// The missing file has not been looked for again yet.
    wave_waiting: [bool; 4],
}

impl Default for DecksCdState {
    fn default() -> Self {
        let (history_tx, history_rx) = mpsc::channel();
        let (grid_requests, grid_replies) = beatgrid::spawn();
        let (cover_requests, cover_replies) = cover_art::spawn();
        let (wave_requests, wave_replies) = file_waveform::spawn();
        Self {
            highlighted_row: None,
            loaded_title: [false; 4],
            title_pending: [false; 4],
            history_needed: [false; 4],
            history_checked_at: [None; 4],
            history_tx,
            history_rx,
            grid_requests,
            grid_replies,
            grid_requested: std::array::from_fn(|_| None),
            grid_asked: [None; 4],
            cover_requests,
            cover_replies,
            cover_requested: std::array::from_fn(|_| None),
            wave_requests,
            wave_replies,
            wave_missing: [None; 4],
            wave_waiting: [false; 4],
        }
    }
}

impl Bridge {
    /// A track was loaded on `deck`; `from_s8` when it came from the S8 browser.
    pub(super) fn cd_track_loaded(&mut self, deck: usize, from_s8: bool) {
        if deck < 2 {
            return;
        }
        if from_s8 {
            self.decks_cd.loaded_title[deck] = false;
            self.decks_cd.history_needed[deck] = false;
        } else {
            // Loaded from djay itself: take the title from the PERFORMER feed, and drop the
            // cover of the track loaded before from the S8 browser.
            self.decks_cd.loaded_title[deck] = true;
            self.decks_cd.cover_requested[deck] = None;
            self.ui.deck_covers[deck] = None;
            self.decks_cd.title_pending[deck] = true;
        }
    }

    /// Decks C/D loaded from djay itself have no title from the S8 browser: fill the deck's
    /// details from the PERFORMER feed instead.
    pub(super) fn cd_performer_info(&mut self, deck: usize, update: &performer::Update) {
        match update {
            performer::Update::BrowseRow {
                row: 3,
                title,
                artist,
            } => {
                self.decks_cd.highlighted_row = Some((title.clone(), artist.clone()));
            }
            performer::Update::DeckInfo {
                title,
                bpm,
                key,
                duration_ms,
            } if deck >= 2 && !self.decks[deck].has_track_telemetry => {
                let state = &mut self.decks_cd;
                let info = &mut self.ui.decks[deck];
                let duration = duration_ms.map(|ms| f64::from(ms) / 1000.0);
                // A new length means a new track. Its title is taken once, here, so browsing
                // afterwards does not rename the loaded track.
                if duration.is_some()
                    && duration
                        .zip(info.duration)
                        .is_none_or(|(new, old)| (new - old).abs() > 0.5)
                {
                    state.title_pending[deck] = true;
                }
                if duration.is_some() {
                    info.duration = duration;
                }
                if state.title_pending[deck]
                    && (state.loaded_title[deck] || info.title.is_none() || title.is_some())
                {
                    state.title_pending[deck] = false;
                    let (row_title, row_artist) = state
                        .highlighted_row
                        .clone()
                        .map_or((None, None), |(t, a)| (Some(t), a));
                    info.artist = if title.is_some() { None } else { row_artist };
                    info.title = title
                        .clone()
                        .or(row_title)
                        .or_else(|| Some(format!("Deck {}", ["A", "B", "C", "D"][deck])));
                    state.loaded_title[deck] = true;
                    state.history_needed[deck] = true;
                    state.history_checked_at[deck] = None;
                }
                if bpm.is_some() {
                    info.bpm = *bpm;
                }
                if key.is_some() {
                    info.key = key.clone();
                }
            }
            _ => {}
        }
    }

    /// Beat grids and play-history titles for decks C/D.
    pub(super) fn tick_decks_cd(&mut self) {
        for deck in 2..4 {
            let title = self.ui.decks[deck].title.clone();
            if title != self.decks_cd.grid_requested[deck] {
                self.decks_cd.grid_requested[deck] = title.clone();
                self.decks_cd.grid_asked[deck] =
                    title.as_ref().map(|_| (std::time::Instant::now(), 1));
                self.ui.performer_grids[deck] = None;
                self.ui.file_overviews[deck] = None;
                self.decks_cd.wave_missing[deck] = None;
                self.decks_cd.wave_waiting[deck] = false;
                if let Some(title) = title.filter(|title| !title.is_empty()) {
                    let artist = self.ui.decks[deck].artist.clone();
                    // The whole-track waveform from the audio file, for when djay sends none.
                    let _ = self.decks_cd.wave_requests.send(file_waveform::Request {
                        deck,
                        title: title.clone(),
                        artist: artist.clone(),
                    });
                    let _ = self.decks_cd.grid_requests.send(beatgrid::Request {
                        deck,
                        title,
                        artist,
                    });
                }
            }
        }
        const ASK_AGAIN: Duration = Duration::from_secs(6);
        const MAX_ASKS: u8 = 15;
        for deck in 2..4 {
            // The audio file gives the same levels; djay's live feed has the beats.
            let complete = self.ui.file_overviews[deck].is_some()
                || self.ui.performer_grids[deck]
                    .as_ref()
                    .is_some_and(|grid| !grid.levels.is_empty());
            if !complete
                && let Some((at, asks)) = self.decks_cd.grid_asked[deck]
                && asks < MAX_ASKS
                && at.elapsed() >= ASK_AGAIN
                && let Some(title) = self.decks_cd.grid_requested[deck].clone()
            {
                self.decks_cd.grid_asked[deck] = Some((std::time::Instant::now(), asks + 1));
                let artist = self.ui.decks[deck].artist.clone();
                let _ = self.decks_cd.grid_requests.send(beatgrid::Request {
                    deck,
                    title,
                    artist,
                });
            }
        }
        while let Ok((deck, title, wave)) = self.decks_cd.wave_replies.try_recv() {
            if self.decks_cd.grid_requested[deck].as_deref() == Some(title.as_str()) {
                if let Some(wave) = wave {
                    self.ui.file_overviews[deck] = Some((title, std::sync::Arc::new(wave)));
                } else {
                    let times = self.decks_cd.wave_missing[deck].map_or(0, |(_, times)| times);
                    self.decks_cd.wave_missing[deck] = Some((std::time::Instant::now(), times + 1));
                    self.decks_cd.wave_waiting[deck] = true;
                }
            }
        }
        const LOOK_AGAIN: Duration = Duration::from_secs(3);
        const MAX_LOOKS: u8 = 6;
        for deck in 2..4 {
            if self.decks_cd.wave_waiting[deck]
                && let Some((at, times)) = self.decks_cd.wave_missing[deck]
                && times < MAX_LOOKS
                && at.elapsed() >= LOOK_AGAIN
                && let Some(title) = self.decks_cd.grid_requested[deck].clone()
            {
                self.decks_cd.wave_waiting[deck] = false;
                let artist = self.ui.decks[deck].artist.clone();
                let _ = self.decks_cd.wave_requests.send(file_waveform::Request { deck, title, artist });
            }
        }
        while let Ok((deck, grid)) = self.decks_cd.grid_replies.try_recv() {
            if self.decks_cd.grid_requested[deck].as_deref() == Some(grid.title.as_str()) {
                self.ui.performer_grids[deck] = Some(grid);
            }
        }
        // Cover art for decks C/D without one (loaded in djay, or the bridge restarted): read
        // the picture embedded in the track's audio file.
        for deck in 2..4 {
            let title = self.ui.decks[deck].title.clone();
            let placeholder = title
                .as_deref()
                .is_some_and(|t| t == format!("Deck {}", ["A", "B", "C", "D"][deck]));
            if title != self.decks_cd.cover_requested[deck]
                && !placeholder
                && self.ui.deck_covers[deck].is_none()
                && !self.decks[deck].has_track_telemetry
            {
                self.decks_cd.cover_requested[deck] = title.clone();
                if let Some(title) = title.filter(|title| !title.is_empty()) {
                    let artist = self.ui.decks[deck].artist.clone();
                    let _ = self.decks_cd.cover_requests.send(cover_art::Request {
                        deck,
                        title,
                        artist,
                    });
                }
            }
        }
        while let Ok((deck, title, picture)) = self.decks_cd.cover_replies.try_recv() {
            if self.ui.decks[deck].title.as_deref() == Some(title.as_str())
                && self.ui.deck_covers[deck].is_none()
                && !self.decks[deck].has_track_telemetry
            {
                self.ui.set_deck_cover(deck, &picture);
            }
        }
        // Name the track from djay's play history (written when it starts playing).
        while let Ok((deck, duration, track)) = self.decks_cd.history_rx.try_recv() {
            if self.decks_cd.history_needed[deck]
                && self.ui.decks[deck]
                    .duration
                    .is_some_and(|d| (d - duration).abs() < 0.5)
            {
                eprintln!(
                    "Deck {} track from djay history: {} – {}",
                    ["A", "B", "C", "D"][deck],
                    track.title,
                    track.artist.as_deref().unwrap_or("")
                );
                self.ui.decks[deck].title = Some(track.title);
                self.ui.decks[deck].artist = track.artist;
                self.decks_cd.history_needed[deck] = false;
            }
        }
        for deck in 2..4 {
            let due = self.decks_cd.history_checked_at[deck]
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(3));
            if self.decks_cd.history_needed[deck]
                && due
                && let Some(duration) = self.ui.decks[deck].duration
            {
                self.decks_cd.history_checked_at[deck] = Some(Instant::now());
                let tx = self.decks_cd.history_tx.clone();
                thread::spawn(move || {
                    if let Some(track) = deck_history::lookup(deck, duration) {
                        let _ = tx.send((deck, duration, track));
                    }
                });
            }
        }
    }
}
