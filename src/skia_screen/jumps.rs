use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Group<'a> {
    Initial(char),
    Bpm(u32),
    Key(&'a str),
    Unknown,
}

pub(super) struct Popup {
    side: usize,
    sort: LibrarySort,
    row: u32,
    until: Instant,
    label: String,
}

pub struct JumpTurn {
    side: usize,
    sort: LibrarySort,
    steps: i32,
    started: Instant,
    waiting: Option<u32>,
}

#[derive(Debug, PartialEq)]
pub enum JumpMove {
    Fetch(u32),
    Select(u32),
}

fn initial(text: &str) -> char {
    text.trim_start()
        .chars()
        .next()
        .filter(|c| c.is_alphabetic())
        .and_then(|c| c.to_uppercase().next())
        .unwrap_or('#')
}

impl ScreenState {
    pub fn queue_jump_turn(&mut self, side: usize, delta: i32) -> bool {
        if !matches!(self.browser_sort.kind, 0..=3 | 8 | 9)
            || !self.has_track_list()
            || self.playlist_highlight.is_some()
            || self.library.row_count.is_none()
        {
            return false;
        }
        if !self
            .library
            .selected
            .is_some_and(|id| matches!(self.row_group(id), Ok(Some(_))))
        {
            return false;
        }
        let steps = self
            .jump_turn
            .as_ref()
            .filter(|turn| turn.sort == self.browser_sort)
            .map_or(delta, |turn| turn.steps.saturating_add(delta));
        self.jump_turn = (steps != 0).then_some(JumpTurn {
            side,
            sort: self.browser_sort,
            steps,
            started: Instant::now(),
            waiting: None,
        });
        true
    }

    fn row_group(&self, id: u32) -> Result<Option<Group<'_>>, u32> {
        let row = self.library.row(id).ok_or(id)?;
        if row.kind != "Track" {
            return Ok(None);
        }
        let text = match self.browser_sort.kind {
            0 => {
                let title = row.title.trim();
                Some(match title.split_once(char::is_whitespace) {
                    Some((article, rest))
                        if article.eq_ignore_ascii_case("the")
                            || article.eq_ignore_ascii_case("a") =>
                    {
                        rest
                    }
                    _ => title,
                })
            }
            1 => {
                let group = match row.bpm {
                    Some(bpm) if bpm.is_finite() && bpm > 0.0 => Group::Bpm(bpm.floor() as u32),
                    _ => Group::Unknown,
                };
                return Ok(Some(group));
            }
            2 => Some(row.artist.as_str()),
            3 => return Ok(Some(row.key.as_deref().map_or(Group::Unknown, Group::Key))),
            kind => self.track_comments.sort_text(&row.title, &row.artist, kind),
        };
        Ok(text.map(initial).map(Group::Initial))
    }

    // Walk in display order so descending sorts and missing letters need no special cases.
    fn jump_target(&self, start: u32, steps: i32) -> Result<u32, u32> {
        let mut cursor = start;
        let mut target = start;
        let Some(mut group) = self.row_group(start)? else {
            return Ok(start);
        };
        let mut remaining = steps.unsigned_abs();
        while let Some(next) = cursor.checked_add_signed(steps.signum()) {
            if u64::from(next) >= self.library.row_count.unwrap_or(0) {
                break;
            }
            let Some(key) = self.row_group(next)? else {
                break;
            };
            if key != group {
                if remaining == 0 {
                    break;
                }
                remaining -= 1;
                group = key;
                target = next;
                if steps > 0 && remaining == 0 {
                    break;
                }
            } else if steps < 0 && target != start {
                // Land at the first displayed row of the preceding group.
                target = next;
            }
            cursor = next;
        }
        Ok(target)
    }

    pub(super) fn jump_popup_label(&self, side: usize, now: Instant) -> Option<&str> {
        let popup = self.jump_popup.as_ref()?;
        (popup.side == side
            && popup.sort == self.browser_sort
            && now < popup.until
            && self.browser_highlight() == Some(popup.row))
        .then_some(popup.label.as_str())
    }

    pub fn next_jump_move(&mut self) -> Option<JumpMove> {
        let mut turn = self.jump_turn.take()?;
        if !self.browser_screens[turn.side]
            || turn.sort != self.browser_sort
            || turn.started.elapsed() >= Duration::from_secs(3)
        {
            return None;
        }
        let start = self.library.selected?;
        let target = match turn.waiting {
            Some(id) if self.library.row(id).is_none() => Err(id),
            _ => self.jump_target(start, turn.steps),
        };
        match target {
            Ok(row) => {
                let group = self.row_group(row).ok()??;
                let label = match group {
                    Group::Initial(letter) => letter.to_string(),
                    Group::Bpm(bpm) => bpm.to_string(),
                    Group::Key(key) => open_key(key),
                    Group::Unknown => "—".into(),
                };
                self.jump_popup = Some(Popup {
                    side: turn.side,
                    sort: turn.sort,
                    row,
                    label,
                    until: Instant::now() + Duration::from_millis(850),
                });
                (row != start).then_some(JumpMove::Select(row))
            }
            Err(id) => {
                turn.waiting = Some(id);
                let first = if turn.steps < 0 {
                    id.saturating_sub(6)
                } else {
                    id
                };
                self.jump_turn = Some(turn);
                Some(JumpMove::Fetch(first))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::LibraryRow;

    fn tracks() -> ScreenState {
        let mut state = ScreenState::default();
        state.browser_screens[1] = true;
        state.browser_sort.kind = 0;
        state.update_library(LibraryUpdate {
            selected: Some(1),
            row_count: Some(6),
            rows: ["123", " Alpha", "apple", "Delta", "Down", "Zulu"]
                .into_iter()
                .enumerate()
                .map(|(i, title)| LibraryRow {
                    id: i as u32,
                    title: title.into(),
                    kind: "Track".into(),
                    artist: if i < 4 { "Zed" } else { "Ada" }.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        state
    }

    #[test]
    fn key_jumps_keep_major_and_minor_separate() {
        let mut state = tracks();
        state.browser_sort.kind = 3;
        // Camelot 12B and 12A display as Open Key 5d and 5m.
        for (row, key) in state
            .library
            .rows
            .iter_mut()
            .zip(["11A", "12B", "12B", "12A", "12A", "1B"])
        {
            row.key = Some(key.into());
        }
        for (delta, row, label) in [(1, 3, "5m"), (-1, 1, "5d"), (2, 5, "6d")] {
            assert!(state.queue_jump_turn(1, delta));
            assert_eq!(state.next_jump_move(), Some(JumpMove::Select(row)));
            state.library.selected = Some(row);
            assert_eq!(state.jump_popup_label(1, Instant::now()), Some(label));
        }
        state.browser_sort.ascending = false;
        state.library.rows.reverse();
        for (id, row) in state.library.rows.iter_mut().enumerate() {
            row.id = id as u32;
        }
        assert_eq!(state.jump_target(1, 1), Ok(3));
        assert_eq!(state.jump_target(4, -1), Ok(1));
    }

    #[test]
    fn bpm_sections_skip_gaps_and_land_on_first_track() {
        let mut state = tracks();
        state.browser_sort.kind = 1;
        for (row, bpm) in state.library.rows.iter_mut().zip([
            None,
            Some(120.0),
            Some(120.99),
            Some(122.1),
            Some(122.9),
            Some(125.0),
        ]) {
            row.bpm = bpm;
        }
        assert_eq!(state.jump_target(1, 2), Ok(5));
        assert_eq!(state.jump_target(5, -1), Ok(3));
        assert_eq!(state.jump_target(3, -1), Ok(1));
        assert_eq!(state.jump_target(1, -1), Ok(0));
        assert!(state.queue_jump_turn(1, 1));
        assert_eq!(state.next_jump_move(), Some(JumpMove::Select(3)));
        state.library.selected = Some(3);
        assert_eq!(state.jump_popup_label(1, Instant::now()), Some("122"));
    }

    #[test]
    fn popup_only_appears_on_active_side_and_expires() {
        let mut state = tracks();
        assert!(state.queue_jump_turn(1, 1));
        assert_eq!(state.next_jump_move(), Some(JumpMove::Select(3)));
        state.library.selected = Some(3);
        let now = Instant::now();
        assert_eq!(state.jump_popup_label(1, now), Some("D"));
        assert_eq!(state.jump_popup_label(0, now), None);
        assert_eq!(
            state.jump_popup_label(1, now + Duration::from_secs(1)),
            None
        );
    }

    #[test]
    fn title_jumps_ignore_leading_the_and_a() {
        let mut state = tracks();
        state.library.rows[2].title = "  tHE   Apple".into();
        state.library.rows[3].title = "The Delta".into();
        assert_eq!(state.jump_target(1, 1), Ok(3));
        assert_eq!(state.jump_target(2, 1), Ok(3));
        assert_eq!(state.jump_target(5, -1), Ok(3));
        assert_eq!(state.jump_target(3, -1), Ok(1));
        for title in ["A Dream", "  a   Dream"] {
            state.library.rows[3].title = title.into();
            assert_eq!(state.jump_target(2, 1), Ok(3));
            assert_eq!(state.jump_target(5, -1), Ok(3));
        }
        for title in ["A", "Alive", "An Echo"] {
            state.library.rows[3].title = title.into();
            assert_eq!(state.row_group(3), Ok(Some(Group::Initial('A'))));
        }
        for title in ["Theme", "The", "The  "] {
            state.library.rows[3].title = title.into();
            assert_eq!(state.row_group(3), Ok(Some(Group::Initial('T'))));
        }
        state.browser_sort.kind = 2;
        state.library.rows[3].artist = "The Doors".into();
        assert_eq!(state.row_group(3), Ok(Some(Group::Initial('T'))));
    }

    #[test]
    fn jump_by_displayed_group_in_both_directions() {
        let mut state = tracks();
        for (start, steps, target) in [
            (1, 1, 3),
            (1, 2, 5),
            (5, -1, 3),
            (4, -1, 1),
            (5, -3, 0),
            (5, 1, 5),
            (0, -1, 0),
        ] {
            assert_eq!(state.jump_target(start, steps), Ok(target));
        }
        state.browser_sort = LibrarySort {
            kind: 2,
            ascending: false,
        };
        assert_eq!(state.jump_target(1, 1), Ok(4));
        assert_eq!(state.jump_target(5, -1), Ok(0));
        assert_eq!(initial("  9"), initial("!"));
        assert_eq!(initial("É"), initial("é"));
    }

    #[test]
    fn request_missing_rows_before_jumping_and_cancel_on_sort_change() {
        let mut state = tracks();
        let row = state.library.rows.remove(2);
        assert!(state.queue_jump_turn(1, 1));
        assert_eq!(state.next_jump_move(), Some(JumpMove::Fetch(2)));
        assert_eq!(state.library.selected, Some(1));
        state.update_library(LibraryUpdate {
            rows: vec![row],
            ..Default::default()
        });
        assert_eq!(state.next_jump_move(), Some(JumpMove::Select(3)));
        assert_eq!(state.next_jump_move(), None);
        assert!(state.queue_jump_turn(1, 1));
        state.browser_sort.ascending = false;
        assert_eq!(state.next_jump_move(), None);
    }

    #[test]
    fn opposite_turns_cancel_and_unsupported_fields_keep_normal_scroll() {
        let mut state = tracks();
        assert!(state.queue_jump_turn(1, 1));
        assert!(state.queue_jump_turn(1, -1));
        assert_eq!(state.next_jump_move(), None);
        for kind in [4, 5, 6, 7, 10] {
            state.browser_sort.kind = kind;
            assert!(!state.queue_jump_turn(1, 1));
        }
        state.browser_sort.kind = 0;
        for row in &mut state.library.rows {
            row.kind = "Playlist".into();
        }
        assert!(!state.queue_jump_turn(1, 1));
    }
}
