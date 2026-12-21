use super::{App, Display, view::model};
use crate::{
    DropTarget, WallRelay,
    layout::{
        self, Layout,
        arrange::{self, Side},
    },
};
use std::collections::VecDeque;

const NUDGES: [(i32, i32); 4] = [(-1, 0), (0, -1), (0, 1), (1, 0)];

pub(super) struct Arrangement {
    original: Layout,
    history: VecDeque<Layout>,
    reference: String,
    alignment: usize,
}

impl App {
    fn independent(&self) -> impl Iterator<Item = (usize, &Display)> {
        self.screens.iter().enumerate().filter(|(_, d)| {
            self.editor
                .draft
                .get(&d.key)
                .is_some_and(|p| p.mirror.is_none())
        })
    }

    fn reference(&self) -> Option<&str> {
        let session = self.editor.arrangement.as_ref()?;
        self.independent()
            .filter(|(_, d)| d.key != self.selected)
            .min_by_key(|(_, d)| {
                let p = &self.editor.draft[&d.key];
                (d.key != session.reference, p.x != 0 || p.y != 0)
            })
            .map(|(_, d)| d.key.as_str())
    }

    pub(super) fn render_arrangement(&self, ui: &WallRelay) {
        ui.set_can_arrange(self.independent().count() >= 2);
        ui.set_connected(layout::validate_geometry(&self.editor.draft).is_ok());
        let Some(session) = &self.editor.arrangement else {
            return;
        };
        let name = |(i, d): (usize, &Display)| format!("{} · {}", i + 1, d.name).into();
        ui.set_display_names(model(self.independent().map(name).collect()));
        ui.set_display_index(
            self.independent()
                .position(|(_, d)| d.key == self.selected)
                .map_or(-1, |i| i as i32),
        );
        let references = || self.independent().filter(|(_, d)| d.key != self.selected);
        ui.set_reference_names(model(references().map(name).collect()));
        let reference = self.reference().unwrap_or_default();
        ui.set_reference_index(
            references()
                .position(|(_, d)| d.key == reference)
                .map_or(-1, |i| i as i32),
        );
        ui.set_alignment_index(session.alignment as i32);
        ui.set_can_undo(!session.history.is_empty());
        ui.set_free_edges(model(
            Side::ALL
                .iter()
                .map(|side| {
                    side.place(
                        &self.editor.draft,
                        &self.selected,
                        reference,
                        session.alignment,
                    )
                    .is_ok()
                })
                .collect(),
        ));
        ui.set_free_nudges(model(
            (0..NUDGES.len()).map(|i| self.nudge(i).is_ok()).collect(),
        ));
    }

    fn nudge(&self, i: usize) -> Result<Layout, String> {
        let &(dx, dy) = NUDGES.get(i).ok_or("Invalid direction.")?;
        let p = self
            .editor
            .draft
            .get(&self.selected)
            .ok_or("Choose a display.")?;
        arrange::placed(&self.editor.draft, &self.selected, p.x + dx, p.y + dy)
    }

    fn stage_move(&mut self, next: Layout) {
        let Some(session) = &mut self.editor.arrangement else {
            return;
        };
        if self.editor.draft != next {
            if session.history.len() >= 64 {
                session.history.pop_front();
            }
            session
                .history
                .push_back(std::mem::replace(&mut self.editor.draft, next));
        }
    }

    pub(super) fn cancel_arrangement(&mut self) {
        if let Some(session) = self.editor.arrangement.take() {
            self.editor.draft = session.original;
        }
    }

    pub(super) fn arrange_action(&mut self, name: &str, i: usize) -> Result<(), String> {
        if name == "arrange" {
            if self.editor.arrangement.is_some() || self.independent().count() < 2 {
                return Err("Connect or extend a second display to arrange screens.".into());
            }
            if let Some(source) = self
                .editor
                .draft
                .get(&self.selected)
                .and_then(|p| p.mirror.clone())
            {
                self.selected = source;
            }
            self.editor.arrangement = Some(Arrangement {
                original: self.editor.draft.clone(),
                history: VecDeque::new(),
                reference: String::new(),
                alignment: 1,
            });
            return Ok(());
        }
        if self.editor.arrangement.is_none() {
            return Ok(());
        }
        let draft = &self.editor.draft;
        let key = &self.selected;
        match name {
            "arrange-cancel" => self.cancel_arrangement(),
            "arrange-done" => {
                layout::validate_geometry(draft)?;
                self.editor.arrangement = None;
            }
            "arrange-undo" => {
                if let Some(previous) = self.editor.arrangement.as_mut().unwrap().history.pop_back()
                {
                    self.editor.draft = previous;
                }
            }
            "arrange-row" => self.stage_move(arrange::line_up(draft)?),
            "arrange-select" => {
                let id = self
                    .independent()
                    .nth(i)
                    .ok_or("Display disconnected.")?
                    .1
                    .key
                    .clone();
                self.selected = id;
            }
            "arrange-reference" => {
                let id = self
                    .independent()
                    .filter(|(_, d)| d.key != *key)
                    .nth(i)
                    .ok_or("Display disconnected.")?
                    .1
                    .key
                    .clone();
                self.editor.arrangement.as_mut().unwrap().reference = id;
            }
            "arrange-align" if i <= 2 => self.editor.arrangement.as_mut().unwrap().alignment = i,
            "arrange-place" => {
                let anchor = self.reference().ok_or("Choose a reference display.")?;
                let side = Side::ALL.get(i).ok_or("Choose a side.")?;
                let alignment = self.editor.arrangement.as_ref().unwrap().alignment;
                let next = side.place(draft, key, anchor, alignment)?;
                self.stage_move(next);
            }
            "arrange-nudge" => {
                if let Ok(next) = self.nudge(i) {
                    self.stage_move(next);
                }
            }
            _ => {}
        }
        Ok(())
    }

    // The guide and the final drop share exactly the same desktop coordinates.
    pub(super) fn snap(&self, index: i32, dx: i32, dy: i32, radius: i32) -> Option<DropTarget> {
        self.editor.arrangement.as_ref()?;
        let key = &self.screens.get(index as usize)?.key;
        let p = self.editor.draft.get(key)?;
        let (x, y) = arrange::snap(
            &self.editor.draft,
            key,
            p.x.saturating_add(dx),
            p.y.saturating_add(dy),
            radius,
        )?;
        let moved = layout::Placement { x, y, ..p.clone() };
        let (_, neighbor, side) = self
            .independent()
            .filter(|(_, d)| d.key != *key)
            .filter_map(|(i, d)| {
                let other = &self.editor.draft[&d.key];
                let (w, h) = moved.intersection(other);
                let side = match (w, h) {
                    (0, 1..) => {
                        if x < other.x {
                            "left of"
                        } else {
                            "right of"
                        }
                    }
                    (1.., 0) => {
                        if y < other.y {
                            "above"
                        } else {
                            "below"
                        }
                    }
                    _ => return None,
                };
                Some((w.max(h), i + 1, side))
            })
            .max_by_key(|(length, _, _)| *length)?;
        Some(DropTarget {
            hint: format!(
                "Display {} {side} display {neighbor}  ·  Release to place",
                index + 1
            )
            .into(),
            dx: x - p.x,
            dy: y - p.y,
            valid: true,
        })
    }

    pub(super) fn drag(&mut self, index: i32, target: DropTarget) {
        if self.editor.arrangement.is_none() || self.editor.pending.is_some() {
            return;
        }
        let Some(d) = self.screens.get(index as usize) else {
            return;
        };
        let Some(p) = self.editor.draft.get(&d.key) else {
            return;
        };
        if p.mirror.is_some() {
            return;
        }
        self.selected = d.key.clone();
        self.notice.clear();
        if target.valid
            && let Ok(next) = arrange::placed(
                &self.editor.draft,
                &self.selected,
                p.x + target.dx,
                p.y + target.dy,
            )
        {
            self.stage_move(next);
        } else {
            self.notice = "Move an outer screen first, or line up the displays in a row.".into();
        }
        self.render();
    }
}
