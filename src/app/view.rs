use super::{App, Generation, INTERVALS, PAGE_SIZE, with_app};
use crate::{Monitor, Tile, platform};
use slint::{Image, ModelRc, SharedPixelBuffer, SharedString, VecModel};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct Previews {
    generation: Generation,
    pub(super) wanted: Vec<PathBuf>,
    pub(super) images: HashMap<PathBuf, Image>,
}

impl Previews {
    pub(super) fn clear(&mut self) {
        drop(self.generation.start());
        self.wanted.clear();
        self.images.clear();
    }

    pub(super) fn get(&self, path: &Path) -> Image {
        self.images.get(path).cloned().unwrap_or_default()
    }

    fn request(&mut self, mut wanted: Vec<PathBuf>) {
        // Keep monitor previews ahead of the thumbnail grid.
        let mut seen = std::collections::HashSet::new();
        wanted.retain(|p| !p.as_os_str().is_empty() && seen.insert(p.clone()));
        if wanted == self.wanted {
            return;
        }
        self.wanted = wanted;
        self.images.retain(|path, _| self.wanted.contains(path));
        let cancelled = self.generation.start();
        let missing: Vec<_> = self
            .wanted
            .iter()
            .filter(|p| !self.images.contains_key(*p))
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        std::thread::spawn(move || {
            // Rapid page switches must not stack concurrent full-resolution decodes.
            static DECODER: std::sync::Mutex<()> = std::sync::Mutex::new(());
            for path in missing {
                let guard = DECODER.lock().unwrap_or_else(|e| e.into_inner());
                if cancelled() {
                    return;
                }
                let pixels = platform::thumb(&path);
                drop(guard);
                let stale = cancelled.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if stale() {
                        return;
                    }
                    with_app(|app| {
                        let image = pixels
                            .map(|p| {
                                let mut buf = SharedPixelBuffer::<slint::Rgba8Pixel>::new(p.w, p.h);
                                buf.make_mut_bytes().copy_from_slice(&p.rgba);
                                Image::from_rgba8_premultiplied(buf)
                            })
                            .unwrap_or_default();
                        app.previews.images.insert(path, image);
                        #[cfg(feature = "ui-test")]
                        super::desktop_test::preview_ready();
                        app.render();
                    })
                });
            }
        });
    }
}

pub(super) fn model<T: 'static + Clone>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

fn filename(path: &Path) -> SharedString {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .as_ref()
        .into()
}

// Reserve one caption/stand gutter between vertically disjoint screens.
// A portrait screen spanning two rows belongs halfway between their centers.
fn map_rows(screens: &[super::Display]) -> (i32, Vec<f32>) {
    let ranks = |reverse: bool| {
        let mut order: Vec<_> = (0..screens.len()).collect();
        let top = |i: usize| {
            if reverse {
                -screens[i].y - screens[i].h
            } else {
                screens[i].y
            }
        };
        order.sort_by(|&a, &b| top(a).total_cmp(&top(b)));
        let mut ends = f32::INFINITY;
        let mut rank = 0;
        let mut rows = vec![0; screens.len()];
        for i in order {
            if top(i) >= ends {
                rank += 1;
                ends = f32::INFINITY;
            }
            ends = ends.min(top(i) + screens[i].h);
            rows[i] = rank;
        }
        (rank, rows)
    };
    let (count, above) = ranks(false);
    let (_, below) = ranks(true);
    (
        count,
        above
            .into_iter()
            .zip(below)
            .map(|(a, b)| (a - b) as f32 * 0.5)
            .collect(),
    )
}

impl App {
    pub(super) fn render(&mut self) {
        let Some(ui) = &self.ui else { return };
        self.show_shortcuts();
        ui.set_dark(platform::dark());
        ui.set_login(self.login);
        ui.set_windows(cfg!(windows));
        ui.set_show_login(self.config.show_on_login);
        ui.set_minimize_tray(self.config.minimize_to_tray || self.config.hide_taskbar);
        ui.set_show_taskbar(!self.config.hide_taskbar);
        ui.set_force_software(self.config.software);
        ui.set_using_software(self.software);
        ui.set_background_mode(!self.config.quit_on_close);
        ui.set_notice(self.notice.as_str().into());
        ui.set_arranging(self.editor.arrangement.is_some());
        let screens = &self.screens;
        let Some(screen) = screens.iter().find(|s| s.key == self.selected) else {
            ui.set_editing_collage(false);
            ui.set_collage_active(false);
            ui.set_monitors(Default::default());
            ui.set_tiles(Default::default());
            ui.set_folders(Default::default());
            ui.set_display_name("No active display".into());
            ui.set_display_names(Default::default());
            ui.set_display_index(-1);
            ui.set_sizes(Default::default());
            ui.set_rates(Default::default());
            ui.set_turn_names(Default::default());
            ui.set_changed_layout(false);
            ui.set_can_arrange(false);
            ui.set_can_read_brightness(false);
            ui.set_mode_info(Default::default());
            ui.set_coordinates(Default::default());
            ui.set_mirror_names(Default::default());
            ui.set_countdown(0);
            ui.set_resolution(Default::default());
            ui.set_details(Default::default());
            ui.set_filename(Default::default());
            ui.set_total(0);
            return;
        };
        self.render_workspace(ui, screen);
        self.render_arrangement(ui);
        let mut map = self.screens.clone();
        if ui.get_workspace() > 0 {
            for s in &mut map {
                if let Some(p) = self.editor.draft.get(&s.key) {
                    s.x = p.x as f32;
                    s.y = p.y as f32;
                    s.w = p.mode.width as f32;
                    s.h = p.mode.height as f32;
                    if p.mirror.is_some() && !ui.get_arranging() {
                        s.x += 80.;
                        s.y += 80.;
                    }
                    if p.x == 0 && p.y == 0 && p.mirror.is_none() {
                        s.name.push_str(" · Main");
                    }
                }
            }
        }
        let screens = &map;
        let left = screens.iter().map(|s| s.x).fold(f32::INFINITY, f32::min);
        let right = screens
            .iter()
            .map(|s| s.x + s.w)
            .fold(f32::NEG_INFINITY, f32::max);
        let top = screens.iter().map(|s| s.y).fold(f32::INFINITY, f32::min);
        let bottom = screens
            .iter()
            .map(|s| s.y + s.h)
            .fold(f32::NEG_INFINITY, f32::max);
        let mut wanted = Vec::new();
        let (gutters, rows) = map_rows(screens);
        ui.set_gutters(gutters);
        let monitors = screens
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let mirror = if ui.get_workspace() > 0 {
                    self.editor
                        .draft
                        .get(&s.key)
                        .and_then(|p| p.mirror.as_ref())
                } else {
                    s.caps.mirror.as_ref()
                };
                let source = mirror
                    .and_then(|key| screens.iter().find(|d| d.key == *key))
                    .unwrap_or(s);
                let p = &self.config.displays[&source.key];
                let player = &self.players[&source.key];
                let path = player
                    .current(p)
                    .map(|i| &player.items[i].path)
                    .unwrap_or(&source.desktop);
                wanted.push(path.clone());
                let mut monitor = Monitor {
                    name: s.name.as_str().into(),
                    mirrored: mirror.is_some(),
                    row: rows[i],
                    laptop: s.builtin,
                    active: s.key == self.selected
                        || (ui.get_workspace() == 0 && source.key == self.selected),
                    cx: s.x + (s.w - left - right) / 2.,
                    cy: s.y + (s.h - top - bottom) / 2.,
                    w: s.w,
                    h: s.h,
                    photo: self
                        .movies
                        .preview(&source.key)
                        .unwrap_or_else(|| self.previews.get(path)),
                    fit: self.fits.get(&source.key).copied().unwrap_or_default() as i32,
                    ..Default::default()
                };
                self.effects.decorate(&source.key, &mut monitor);
                monitor
            })
            .collect();
        ui.set_span_w(right - left);
        ui.set_span_h(bottom - top);
        ui.set_monitors(model(monitors));
        ui.set_display_name(screen.name.as_str().into());
        ui.set_resolution(
            format!(
                "{} × {}  ·  {}",
                screen.width,
                screen.height,
                screen.orientation()
            )
            .into(),
        );
        ui.set_portrait(screen.width < screen.height);
        let p = &self.config.displays[&self.selected];
        ui.set_fit_index(self.fits.get(&self.selected).copied().unwrap_or_default() as i32);
        let (style, ms) = p.timing(p.collage_enabled);
        ui.set_transition_index(style as i32);
        ui.set_duration_index(
            super::Transition::DURATIONS
                .iter()
                .position(|&value| value == ms)
                .unwrap_or(1) as i32,
        );
        ui.set_slides(p.slides);
        ui.set_video_active(self.movies.contains(&self.selected));
        ui.set_shuffled(p.shuffle);
        ui.set_paused(p.paused);
        ui.set_frequency(INTERVALS.iter().position(|&m| m == p.minutes).unwrap_or(3) as i32);
        ui.set_folder_start(self.folder_start as i32);
        ui.set_folder_count(p.folders.len() as i32);
        ui.set_folders(model(
            p.folders
                .iter()
                .skip(self.folder_start)
                .take(2)
                .map(|f| filename(f))
                .collect(),
        ));
        let player = &self.players[&self.selected];
        let items = &player.items;
        let pages = items.len().div_ceil(PAGE_SIZE);
        self.page = self.page.min(pages.saturating_sub(1));
        ui.set_pages(pages as i32);
        ui.set_page(self.page as i32);
        ui.set_total(items.len() as i32);
        let tiles = items
            .iter()
            .skip(self.page * PAGE_SIZE)
            .take(PAGE_SIZE)
            .map(|f| {
                wanted.push(f.path.clone());
                Tile {
                    name: filename(&f.path),
                    video: crate::video::is_video(&f.path),
                    active: Some(&f.path) == p.current.as_ref(),
                    photo: self.previews.get(&f.path),
                }
            })
            .collect();
        ui.set_tiles(model(tiles));
        if let Some(i) = player.current(p) {
            let f = &items[i];
            ui.set_filename(filename(&f.path));
            ui.set_details(
                format!(
                    "{} × {}  ·  {}  ·  {} of {}",
                    f.width,
                    f.height,
                    if crate::video::is_video(&f.path) {
                        if p.slides && items.len() > 1 {
                            "Muted · Plays once"
                        } else {
                            "Muted · Loops"
                        }
                    } else {
                        screen.orientation()
                    },
                    i + 1,
                    items.len()
                )
                .into(),
            );
        } else {
            let status = if self.scanning {
                "Scanning folders…"
            } else if screen.caps.mirror.is_some() {
                "Wallpaper follows the mirror source"
            } else if !p.slides && p.single.is_some() {
                "Wallpaper missing or orientation changed"
            } else if p.slides && !p.folders.is_empty() && items.is_empty() {
                "No wallpapers match this display orientation"
            } else {
                "No wallpaper selected"
            };
            ui.set_filename(status.into());
            ui.set_details(format!("{} matching wallpapers", items.len()).into());
        }
        self.show_collage(ui, &mut wanted);
        self.previews.request(wanted);
    }
}
