//! A draft is isolated from the running wallpaper. Only a successful
//! desktop change promotes it to the saved per-display composition.
use super::{App, Generation, HashMap, PAGE_SIZE, PathBuf, Transition, library, view, with_app};
use crate::{
    Piece, WallRelay,
    cards::{self, Deck},
    collage::{self, Cell, Collage},
    library::Photo,
};
use slint::Model;
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Default)]
pub(super) struct Workspace {
    edit: Option<Editor>,
    batches: HashMap<String, Batch>,
}

#[derive(Default)]
struct Editor {
    draft: Collage,
    photos: Vec<Photo>,
    undo: Vec<Collage>,
    selected: Option<usize>,
    drag: Option<Drag>,
    page: usize,
    scan: Cancel,
    busy: bool,
}

struct Drag {
    start: Cell,
    x: f32,
    y: f32,
    resize: bool,
    moved: bool,
}

#[derive(Default)]
struct Cancel(Generation);
impl Drop for Cancel {
    fn drop(&mut self) {
        drop(self.0.start());
    }
}
#[derive(Default)]
struct Batch {
    cancel: Cancel,
    ready: Option<Prepared>,
    requested: bool,
}

struct Prepared {
    draft: Collage,
    photo: Photo,
    preview: tiny_skia::Pixmap,
    deck: Option<Deck>,
}
impl Editor {
    fn remember(&mut self, before: Collage) {
        if self.undo.len() == 40 {
            self.undo.remove(0);
        }
        self.undo.push(before);
    }
    fn piece(&self, i: usize, previews: &view::Previews) -> Piece {
        let c = &self.draft.cells[i];
        Piece {
            left: c.x,
            top: c.y,
            fw: c.w,
            fh: c.h,
            active: self.selected == Some(i),
            photo: previews.get(&c.file),
        }
    }
}

impl Workspace {
    pub(super) fn upcoming(&self, key: &str) -> Option<(&Collage, &tiny_skia::Pixmap)> {
        let ready = self.batches.get(key)?.ready.as_ref()?;
        Some((&ready.draft, &ready.preview))
    }
    pub(super) fn editing(&self) -> bool {
        self.edit.is_some()
    }
    pub(super) fn cancel(&mut self, key: &str) {
        self.edit = None;
        self.batches.remove(key);
    }
}
impl App {
    fn collage_size(&self, key: &str) -> (u32, u32) {
        let d = self.screens.iter().find(|s| s.key == key).unwrap();
        (d.width, d.height)
    }

    pub(super) fn show_collage(&self, ui: &WallRelay, wanted: &mut Vec<PathBuf>) {
        let key = &self.selected;
        let p = &self.config.displays[key];
        let (w, h) = self.collage_size(key);
        ui.set_canvas_ratio(w as f32 / h as f32);
        ui.set_collage_active(p.collage_enabled);
        ui.set_auto_collage(p.automatic());
        if p.collage_enabled
            && let Some(c) = &p.collage
        {
            ui.set_collage_name(
                format!(
                    "{}  ·  {} photos",
                    c.folder.file_name().unwrap_or_default().to_string_lossy(),
                    c.cells.len()
                )
                .into(),
            );
            ui.set_batch_status(
                if !c.automatic {
                    "Fixed layout · Photos stay in place"
                } else if p.paused {
                    "Automatic slideshow paused"
                } else if self
                    .collages
                    .batches
                    .get(key)
                    .is_some_and(|b| b.ready.is_some())
                {
                    "Next batch ready"
                } else {
                    "Preparing the next batch…"
                }
                .into(),
            );
        }
        ui.set_editing_collage(self.collages.editing());
        let Some(e) = &self.collages.edit else {
            ui.set_pieces(Default::default());
            ui.set_candidates(Default::default());
            return;
        };
        ui.set_draft_auto(e.draft.automatic);
        ui.set_draft_busy(e.busy);
        ui.set_draft_undo(!e.undo.is_empty());
        ui.set_draft_selected(e.selected.is_some());
        ui.set_draft_gap(e.draft.gap as i32);
        ui.set_photo_page(e.page as i32);
        ui.set_photo_count(e.photos.len() as i32);
        ui.set_photo_folder(
            e.draft
                .folder
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref()
                .into(),
        );
        ui.set_pieces(view::model(
            e.draft
                .cells
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    wanted.push(c.file.clone());
                    e.piece(i, &self.previews)
                })
                .collect(),
        ));
        ui.set_candidates(view::model(
            e.photos
                .iter()
                .skip(e.page * PAGE_SIZE)
                .take(PAGE_SIZE)
                .map(|f| {
                    wanted.push(f.path.clone());
                    crate::Tile {
                        video: false,
                        name: f
                            .path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .as_ref()
                            .into(),
                        photo: self.previews.get(&f.path),
                        active: e.draft.cells.iter().any(|c| c.file == f.path),
                    }
                })
                .collect(),
        ));
    }

    pub(super) fn collage_pointer(&mut self, event: i32, x: f32, y: f32, hx: f32, hy: f32) {
        let Some(e) = &mut self.collages.edit else {
            return;
        };
        if e.busy {
            return;
        }
        if event == 0 {
            let hit = e
                .draft
                .cells
                .iter()
                .rposition(|c| x >= c.x && x <= c.x + c.w && y >= c.y && y <= c.y + c.h);
            let handle = e.selected.filter(|&i| {
                let c = &e.draft.cells[i];
                (c.x + c.w - x).abs() < hx && (c.y + c.h - y).abs() < hy
            });
            e.selected = handle.or(hit);
            e.drag = e.selected.map(|i| Drag {
                start: e.draft.cells[i].clone(),
                x,
                y,
                resize: handle.is_some(),
                moved: false,
            });
            self.render();
            return;
        }
        if let Some(i) = e.selected
            && let Some(mut drag) = e.drag.take()
        {
            let (dx, dy) = (x - drag.x, y - drag.y);
            if drag.moved || dx.abs() + dy.abs() > 0.004 {
                if !drag.moved {
                    e.remember(e.draft.clone());
                    e.draft.automatic = false;
                    drag.moved = true;
                }
                e.draft.cells[i] = drag.start.drag(dx, dy, drag.resize);
                if let Some(ui) = &self.ui {
                    ui.get_pieces().set_row_data(i, e.piece(i, &self.previews));
                    ui.set_draft_auto(false);
                }
            }
            if event == 1 {
                e.drag = Some(drag)
            } else {
                self.render();
            }
        }
    }

    fn open_collage(&mut self, draft: Collage) {
        let (w, h) = self.collage_size(&self.selected);
        self.collages.cancel(&self.selected);
        let folder = draft.folder.clone();
        let e = self.collages.edit.insert(Editor {
            draft,
            ..Default::default()
        });
        if folder.as_os_str().is_empty() {
            return;
        }
        let stale = e.scan.0.start();
        e.busy = true;
        std::thread::spawn(move || {
            let Some(photos) = library::folder_images(&folder, &stale, &mut 0) else {
                return;
            };
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|a| {
                    if stale() {
                        return;
                    }
                    let Some(e) = &mut a.collages.edit else {
                        return;
                    };
                    e.busy = false;
                    e.photos = photos;
                    if e.draft.cells.is_empty() {
                        if e.photos.len() >= 5 {
                            let _ = e.draft.deal(&e.photos, w as f32 / h as f32);
                        } else {
                            a.notice = if e.photos.is_empty() {
                                "No readable photos. Choose another folder."
                            } else {
                                "Select photos manually or add a folder with at least 5 photos."
                            }
                            .into();
                        }
                    }
                    a.render();
                })
            });
        });
    }

    pub(super) fn collage_action(
        &mut self,
        name: &str,
        index: i32,
        paths: Vec<PathBuf>,
    ) -> Result<(), String> {
        let key = self.selected.clone();
        if key.is_empty() || self.editor.pending.is_some() {
            return Ok(());
        }
        let (w, h) = self.collage_size(&key);
        let aspect = w as f32 / h as f32;
        match name {
            "collage-open" => {
                let p = &self.config.displays[&key];
                let draft = p.collage.clone().unwrap_or_else(|| Collage {
                    folder: p.folders.first().cloned().unwrap_or_default(),
                    ..Default::default()
                });
                self.open_collage(draft);
                return Ok(());
            }
            "collage-folder" => {
                if let Some(folder) = paths.into_iter().next() {
                    self.open_collage(Collage {
                        folder,
                        ..Default::default()
                    });
                }
                return Ok(());
            }
            "collage-cancel" => {
                self.collages.cancel(&key);
                return Ok(());
            }
            _ => {}
        }
        let Some(e) = &mut self.collages.edit else {
            return Ok(());
        };
        if e.busy {
            return Ok(());
        }
        let before = e.draft.clone();
        match name {
            "collage-page" => {
                e.page = e
                    .page
                    .saturating_add_signed(index as isize)
                    .min(e.photos.len().saturating_sub(1) / PAGE_SIZE);
                return Ok(());
            }
            "collage-apply" if !e.draft.cells.is_empty() => {
                e.busy = true;
                self.render_batch(key, before, false, true);
                return Ok(());
            }
            "collage-auto" => e.draft.deal(&e.photos, aspect)?,
            "collage-tile" => {
                e.draft
                    .toggle(&e.photos, e.page * PAGE_SIZE + index as usize, aspect)?
            }
            "collage-tidy" => e.draft.tidy(&e.photos, aspect)?,
            "collage-clear" => {
                e.draft.cells.clear();
                e.draft.automatic = false;
            }
            "collage-front" | "collage-remove" => {
                if let Some(i) = e.selected {
                    let cell = e.draft.cells.remove(i);
                    if name == "collage-front" {
                        e.draft.cells.push(cell);
                    }
                    e.draft.automatic = false;
                }
            }
            "collage-gap" => e.draft.gap = index.clamp(0, 30) as u32,
            "collage-undo" => {
                if let Some(draft) = e.undo.pop() {
                    e.draft = draft;
                }
            }
            _ => return Ok(()),
        }
        e.selected = None;
        e.drag = None;
        if name != "collage-undo" && e.draft != before {
            e.remember(before);
        }
        Ok(())
    }

    // Reuse output slots, except those pinned by the desktop or saved profiles.
    fn output_slot(&self, key: &str) -> PathBuf {
        let mut hash = DefaultHasher::new();
        key.hash(&mut hash);
        let dir = self
            .path
            .as_deref()
            .and_then(|p| p.parent())
            .map(|p| p.join("collages"))
            .unwrap_or_else(|| PathBuf::from("target/ui-test/collages"));
        let mut pinned = self
            .config
            .setups
            .values()
            .flat_map(|s| s.wallpapers.get(key))
            .chain(self.config.displays.get(key))
            .filter_map(|p| p.current.as_ref())
            .collect::<Vec<_>>();
        pinned.extend(self.screens.iter().map(|d| &d.desktop));
        pinned.extend(self.effects.original(key));
        (0..)
            .map(|i| dir.join(format!("{:016x}-{i}.png", hash.finish())))
            .find(|f| !pinned.contains(&f))
            .unwrap()
    }

    fn render_batch(&mut self, key: String, mut draft: Collage, advance: bool, requested: bool) {
        let (w, h) = self.collage_size(&key);
        let path = self.output_slot(&key);
        let previous = self
            .screens
            .iter()
            .find(|s| s.key == key)
            .unwrap()
            .desktop
            .clone();
        let profile = &self.config.displays[&key];
        let old = profile.collage.clone().filter(|_| profile.collage_enabled);
        let cards = profile.collage_transition == Transition::Cards;
        let batch = Batch {
            requested,
            ..Default::default()
        };
        let stale = batch.cancel.0.start();
        self.collages.batches.insert(key.clone(), batch);
        std::thread::spawn(move || {
            // Bound simultaneous high-resolution allocations across monitors.
            static RENDER: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let _guard = RENDER.lock().unwrap_or_else(|e| e.into_inner());
            if stale() {
                return;
            }
            let result = (|| {
                if advance {
                    let photos =
                        library::folder_images(&draft.folder, &stale, &mut 0).ok_or("Cancelled")?;
                    draft.deal(&photos, w as f32 / h as f32)?;
                }
                std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
                let canvas = collage::render(&draft, w, h, &path, &stale)?;
                let scaled = |limit: f32| {
                    let scale = (limit / w.max(h) as f32).min(1.);
                    collage::cover(
                        canvas.as_ref(),
                        (w as f32 * scale).round() as u32,
                        (h as f32 * scale).round() as u32,
                    )
                };
                let preview = scaled(800.).ok_or("Cannot prepare the collage preview.")?;
                let deck = if cards
                    && !stale()
                    && let Some(after) = scaled(1280.)
                {
                    crate::platform::scaled(&previous, 1280).and_then(|p| {
                        let src = tiny_skia::PixmapRef::from_bytes(&p.rgba, p.w, p.h)?;
                        let before = collage::cover(src, after.width(), after.height())?;
                        Some(Deck::new(&before, &after, old.as_ref(), Some(&draft)))
                    })
                } else {
                    None
                };
                Ok::<_, String>(Prepared {
                    draft,
                    photo: Photo {
                        path,
                        width: w,
                        height: h,
                    },
                    preview,
                    deck,
                })
            })();
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|a| {
                    if stale() {
                        return;
                    }
                    let Some(b) = a.collages.batches.get_mut(&key) else {
                        return;
                    };
                    match result {
                        Ok(ready) => {
                            b.ready = Some(ready);
                            if b.requested && a.editor.pending.is_none() && !a.scanning {
                                a.take_batch(&key);
                            }
                        }
                        Err(err) => {
                            a.collages.batches.remove(&key);
                            if advance {
                                a.profile(&key).paused = true;
                            } else if let Some(e) = &mut a.collages.edit {
                                e.busy = false;
                            }
                            a.notice = err;
                        }
                    }
                    a.update();
                })
            });
        });
    }

    fn take_batch(&mut self, key: &str) {
        let Some(Prepared {
            draft,
            photo,
            preview,
            deck,
        }) = self.collages.batches.remove(key).and_then(|b| b.ready)
        else {
            return;
        };
        let editing = self.collages.editing() && self.selected == key;
        if self.apply_with_layout(key, photo.path.clone(), false, Some((&draft, deck))) {
            if self.ui.is_some() {
                self.previews
                    .images
                    .insert(photo.path.clone(), cards::image(&preview));
            }
            let p = self.profile(key);
            p.collage = Some(draft);
            p.collage_enabled = true;
            if editing {
                p.paused = false;
                self.collages.edit = None;
            }
            let player = self.players.get_mut(key).unwrap();
            *player = Default::default();
            player.items.push(photo);
            if self.selected == key {
                self.page = 0;
            }
        } else {
            let p = self.profile(key);
            if editing {
                self.collages.edit.as_mut().unwrap().busy = false;
            } else {
                p.paused = true;
            }
        }
    }

    pub(super) fn advance_collage(&mut self, key: &str) {
        if self.selected == key && self.collages.editing() {
            return;
        }
        self.players.get_mut(key).unwrap().due = None;
        if let Some(batch) = self.collages.batches.get_mut(key) {
            batch.requested = true;
            if batch.ready.is_some() && !self.scanning && self.editor.pending.is_none() {
                self.take_batch(key);
            }
        } else if let Some(c) = self.config.displays[key].collage.clone() {
            self.render_batch(key.to_owned(), c, true, true);
        }
    }

    pub(super) fn queue_batches(&mut self) {
        if self.scanning || self.editor.pending.is_some() {
            return;
        }
        let ready = self
            .collages
            .batches
            .iter()
            .filter(|(_, b)| b.requested && b.ready.is_some())
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        for k in ready {
            self.take_batch(&k);
        }
        let keys = self
            .screens
            .iter()
            .filter(|s| s.caps.mirror.is_none())
            .map(|d| d.key.clone())
            .collect::<Vec<_>>();
        for key in keys {
            let p = &self.config.displays[&key];
            if self.collages.editing() && self.selected == key {
                continue;
            }
            if !p.automatic() {
                self.collages.batches.remove(&key);
                continue;
            }
            if !p.paused
                && !self.collages.batches.contains_key(&key)
                && let Some(c) = p.collage.clone()
            {
                self.render_batch(key, c, true, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_slots_preserve_the_current_photo_and_saved_desktops() {
        let mut app = App::default();
        let key = "left";
        let first = app.output_slot(key);
        let p = library::Profile {
            current: Some(first.clone()),
            ..Default::default()
        };
        app.config.displays.insert(key.into(), p.clone());
        let second = app.output_slot(key);
        assert_ne!(first, second);
        app.config.setups.insert(
            "Keep".into(),
            crate::layout::Setup {
                layout: Default::default(),
                wallpapers: [(key.to_owned(), p)].into(),
            },
        );
        app.profile(key).current = Some(second.clone());
        let third = app.output_slot(key);
        assert_ne!(third, first);
        assert_ne!(third, second);
        app.profile(key).current = Some(third);
        assert_eq!(app.output_slot(key), second);
    }
    #[test]
    fn dismissing_an_editor_cancels_its_scan_and_pending_render() {
        let mut workspace = Workspace {
            edit: Some(Editor::default()),
            ..Default::default()
        };
        let scan = workspace.edit.as_ref().unwrap().scan.0.start();
        let render = workspace
            .batches
            .entry("left".into())
            .or_default()
            .cancel
            .0
            .start();
        assert!(!scan() && !render());
        workspace.cancel("left");
        assert!(scan() && render());
    }
}
