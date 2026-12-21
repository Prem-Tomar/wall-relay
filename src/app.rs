mod arrangement;
mod collages;
mod commands;
#[cfg(feature = "ui-test")]
mod desktop_test;
mod effects;
mod movies;
pub(crate) mod shortcuts;
mod view;
mod workspace;
#[cfg(feature = "ui-test")]
pub use desktop_test::verify;

use crate::{
    WallRelay,
    library::{self, Config, Display, Fit, Scan, Transition},
    platform,
    playback::Playback,
};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const INTERVALS: [u32; 6] = [1, 5, 15, 30, 60, 1440];
const PAGE_SIZE: usize = 6;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app(f: impl FnOnce(&mut App)) {
    APP.with_borrow_mut(|app| {
        if let Some(app) = app {
            f(app);
        }
    });
}

// Post native callbacks to avoid reentrancy from modal dialogs and menus.
#[unsafe(no_mangle)]
pub extern "C" fn wr_event(event: i32) {
    let _ = slint::invoke_from_event_loop(move || with_app(|app| app.event(event)));
}

#[derive(Default)]
struct Generation(Arc<AtomicUsize>);
impl Generation {
    fn start(&self) -> impl Fn() -> bool + Clone + Send + 'static {
        let state = self.0.clone();
        let id = state.fetch_add(1, Ordering::Relaxed) + 1;
        move || state.load(Ordering::Relaxed) != id
    }
}

#[derive(Default)]
struct App {
    editor: workspace::Editor,
    shortcuts: shortcuts::Shortcuts,
    config: Config,
    path: Option<PathBuf>,
    screens: Vec<Display>,
    selected: String,
    players: HashMap<String, Playback>,
    clock: Timer,
    reconnect: Timer,
    folder_changes: Timer,
    scan: Generation,
    scanning: bool,
    restore: bool,
    pending_restore: Option<String>,
    ui: Option<WallRelay>,
    previews: view::Previews,
    fits: HashMap<String, Fit>,
    effects: effects::Effects,
    movies: movies::Movies,
    collages: collages::Workspace,
    sample: Timer,
    page: usize,
    folder_start: usize,
    login: bool,
    software: bool,
    notice: String,
}

pub fn run(
    config: Config,
    path: Option<PathBuf>,
    background: bool,
    software: bool,
) -> Result<(), slint::PlatformError> {
    let mut app = App {
        config,
        path,
        software,
        ..Default::default()
    };
    let _session = platform::install(app.path.is_none())?;
    let _commands = app
        .path
        .as_deref()
        .and_then(|p| p.parent())
        .and_then(|dir| {
            commands::Endpoint::start(dir)
                .map_err(|e| app.notice = format!("CLI unavailable: {e}"))
                .ok()
        });
    app.login = app.path.is_some() && platform::login();
    app.restore_shortcuts();
    app.enumerate();
    if !background {
        app.open()?;
    } else {
        platform::background();
    }
    APP.set(Some(app));
    let result = slint::run_event_loop_until_quit();
    with_app(|app| {
        if let Err(e) = app.effects.finish_all() {
            eprintln!("{e}");
        }
    });
    APP.set(None);
    result
}

impl App {
    fn open(&mut self) -> Result<(), slint::PlatformError> {
        use slint::winit_030::{
            EventResult, WinitWindowAccessor,
            winit::{event::WindowEvent, window::WindowButtons},
        };
        if self.ui.is_none() {
            let ui = WallRelay::new()?;
            ui.set_transitions(view::model(
                Transition::NAMES.iter().map(|s| (*s).into()).collect(),
            ));
            // The backend can recreate its native window and enable maximize
            // when it applies the resize constraints. Check the current handle.
            let mut configured = None;
            let weak = ui.as_weak();
            ui.window().on_winit_window_event(move |window, event| {
                if matches!(
                    event,
                    WindowEvent::Focused(true)
                        | WindowEvent::RedrawRequested
                        | WindowEvent::Resized(_)
                ) {
                    window.with_winit_window(|native| {
                        if configured != Some(native.id()) {
                            configured = Some(native.id());
                            native.set_enabled_buttons(
                                WindowButtons::MINIMIZE | WindowButtons::CLOSE,
                            );
                            if let Some(ui) = weak.upgrade() {
                                #[cfg(windows)]
                                if let Err(e) =
                                    platform::window_options(window, !ui.get_show_taskbar())
                                {
                                    ui.set_notice(e.to_string().into());
                                }
                                #[cfg(target_os = "macos")]
                                platform::activate(ui.window());
                            }
                        }
                    });
                }
                EventResult::Propagate
            });
            ui.on_snap(|i, x, y, r| {
                APP.with_borrow(|app| {
                    app.as_ref()
                        .and_then(|app| app.snap(i, x, y, r))
                        .unwrap_or_default()
                })
            });
            ui.on_drag(|i, target| with_app(|app| app.drag(i, target)));
            ui.on_edit_piece(|event, x, y, hx, hy| {
                with_app(|a| a.collage_pointer(event, x, y, hx, hy))
            });
            ui.on_action(|name, index| {
                let paths = match name.as_str() {
                    "add" => platform::pick(true, true),
                    "collage-folder" => platform::pick(true, false),
                    "choose" => platform::pick(false, false),
                    _ => vec![],
                };
                with_app(|app| app.action(name.as_str(), index, paths));
            });
            ui.window().on_close_requested(|| {
                wr_event(8);
                slint::CloseRequestResponse::HideWindow
            });
            self.ui = Some(ui);
        }
        self.render();
        let ui = self.ui.as_ref().unwrap();
        // Reset any inherited full-screen preference before the first frame.
        ui.window().set_fullscreen(false);
        ui.window().set_maximized(false);
        ui.show()?;
        platform::activate(ui.window());
        Ok(())
    }

    fn event(&mut self, event: i32) {
        // A host display change must not replace the UI test's simulated monitors.
        #[cfg(feature = "ui-test")]
        if event == 5 && self.path.is_none() {
            return;
        }
        if event >= shortcuts::BASE {
            if let Err(e) = self.shortcut(event) {
                self.notice = e;
                self.render();
            }
            return;
        }
        if self.editor.pending.is_some() {
            match event {
                4 | 8 | 9 | 11 => {
                    self.finish_preview(false);
                }
                5 => {
                    if self.path.is_some()
                        && platform::displays().is_ok_and(|d| {
                            d.iter().map(|s| s.key.clone()).collect::<BTreeSet<_>>()
                                != self.connected_keys()
                        })
                    {
                        self.finish_preview(false);
                    } else {
                        self.check_preview();
                    }
                    return;
                }
                2 | 3 | 6 => return,
                _ => {}
            }
        }
        match event {
            1 | 10 => {
                if let Err(e) = self.open() {
                    eprintln!("{e}");
                } else if event == 10 {
                    self.ui.as_ref().unwrap().set_prefs(true);
                }
            }
            2 | 3 => {
                let (keys, paused) = self.slideshows();
                for key in keys {
                    if event == 2 {
                        self.step(&key, true);
                    } else {
                        self.profile(&key).paused = !paused;
                    }
                }
                self.update();
            }
            4 => {
                let _ = slint::quit_event_loop();
            }
            5 => {
                self.collages = Default::default();
                self.clock.stop();
                self.editor.dismiss_labels();
                drop(self.scan.start());
                self.scanning = true;
                self.reconnect
                    .start(TimerMode::SingleShot, Duration::from_millis(500), || {
                        with_app(App::enumerate)
                    });
            }
            // A single folder import can produce hundreds of native events.
            6 => {
                self.folder_changes
                    .start(TimerMode::SingleShot, Duration::from_millis(400), || {
                        with_app(|app| app.rescan(false))
                    })
            }
            7 => {
                self.refresh_fit();
                self.sync_movies();
                self.render();
            }
            8 if self.config.quit_on_close => {
                let _ = slint::quit_event_loop();
            }
            9 if !self.config.minimize_to_tray && !self.config.hide_taskbar => {}
            8 | 9 => {
                self.cancel_arrangement();
                if let Some(ui) = &self.ui {
                    let _ = ui.hide();
                }
                self.ui.take();
                self.sample.stop();
                platform::background();
                self.previews.clear();
            }
            _ => {}
        }
    }

    fn enumerate(&mut self) {
        self.movies = Default::default();
        self.effects = Default::default();
        self.collages = Default::default();
        self.cancel_arrangement();
        self.editor.dismiss_labels();
        let before = self.connected_keys();
        match platform::displays() {
            Ok(screens) if crate::layout::unique_ids(&screens) => self.screens = screens,
            Ok(_) => {
                self.clock.stop();
                drop(self.scan.start());
                self.scanning = false;
                self.pending_restore = None;
                self.screens.clear();
                self.selected.clear();
                self.editor.draft.clear();
                self.editor.chosen.clear();
                self.players.clear();
                self.notice = "Ambiguous display IDs. Reconnect the displays to resume.".into();
                self.render();
                return;
            }
            Err(e) => {
                self.clock.stop();
                drop(self.scan.start());
                self.scanning = false;
                self.notice = e;
                self.render();
                return;
            }
        }
        if before != self.connected_keys() {
            self.pending_restore = None;
            self.reconnected(before);
        }
        self.connect();
    }

    fn connect(&mut self) {
        self.collages = Default::default();
        self.effects = Default::default();
        self.movies = Default::default();
        self.refresh_fit();
        self.cancel_arrangement();
        self.clock.stop();
        self.editor.chosen.clear();
        self.editor.draft = crate::layout::current(&self.screens);
        if !self.screens.iter().any(|d| d.key == self.selected) {
            self.selected = self
                .screens
                .first()
                .map(|s| s.key.clone())
                .unwrap_or_default();
            self.page = 0;
            self.folder_start = 0;
        }
        if self.ui.as_ref().is_some_and(|u| u.get_workspace() == 0)
            && let Some(source) = self
                .screens
                .iter()
                .find(|d| d.key == self.selected)
                .and_then(|d| d.caps.mirror.clone())
        {
            self.selected = source;
        }
        self.players.clear();
        for screen in &self.screens {
            self.players.insert(screen.key.clone(), Playback::default());
            self.config.displays.entry(screen.key.clone()).or_default();
        }
        self.restore = true;
        self.rescan(true);
    }

    fn profile(&mut self, key: &str) -> &mut library::Profile {
        self.config.displays.get_mut(key).unwrap()
    }

    fn rescan(&mut self, sources_changed: bool) {
        let jobs: Vec<_> = self
            .screens
            .iter()
            .filter(|d| d.caps.mirror.is_none())
            .map(|d| (d.clone(), self.config.displays[&d.key].clone()))
            .collect();
        if sources_changed && self.path.is_some() {
            let folders: BTreeSet<_> = jobs
                .iter()
                .filter(|(_, p)| !p.collage_enabled)
                .flat_map(|(_, p)| p.folders.iter().cloned())
                .collect();
            platform::watch(&folders.into_iter().collect::<Vec<_>>());
        }
        if !sources_changed {
            self.previews.clear();
        }
        self.scanning = true;
        let cancelled = self.scan.start();
        std::thread::spawn(move || {
            if let Some(result) = library::scan(jobs, &cancelled) {
                let _ = slint::invoke_from_event_loop(move || {
                    if !cancelled() {
                        with_app(|app| app.finish_scan(result));
                    }
                });
            }
        });
        self.render();
    }

    fn finish_scan(&mut self, scan: Scan) {
        self.scanning = false;
        if scan.unreadable > 0 {
            self.notice = format!("Skipped {} unreadable files or folders.", scan.unreadable);
        }
        let restore = std::mem::take(&mut self.restore);
        for (key, items) in scan.files {
            let player = self.players.get_mut(&key).unwrap();
            let p = &self.config.displays[&key];
            let video = p.current.as_deref().is_some_and(crate::video::is_video);
            let active = self.movies.contains(&key);
            if let Some(path) = player.refresh(items, p, restore || (video && !active)) {
                if !self.apply(&key, path, false) && self.config.displays[&key].slides {
                    self.step(&key, true);
                }
            } else if active && player.current(p).is_none() {
                self.movies.replace(&key, None);
                self.profile(&key).current = None;
            }
        }
        self.reveal();
        if let Some(name) = self.pending_restore.take()
            && let Err(e) = self
                .load_setup(&name)
                .and_then(|_| self.begin_preview(Some(name)))
        {
            self.editor.chosen.clear();
            self.editor.draft = crate::layout::current(&self.screens);
            self.notice = e;
        }
        self.update();
    }

    fn apply(&mut self, key: &str, path: PathBuf, forward: bool) -> bool {
        self.apply_with_layout(key, path, forward, None)
    }
    fn apply_with_layout(
        &mut self,
        key: &str,
        path: PathBuf,
        forward: bool,
        next: Option<(&crate::collage::Collage, Option<crate::cards::Deck>)>,
    ) -> bool {
        let Some(screen) = self.screens.iter_mut().find(|d| d.key == key) else {
            return false;
        };
        if screen.caps.mirror.is_some() {
            return false;
        }
        let profile = self.config.displays.get_mut(key).unwrap();
        let player = self.players.get_mut(key).unwrap();
        let effect = effects::Effect::prepare(
            screen,
            &path,
            profile,
            self.path.is_some(),
            self.movies
                .preview(key)
                .unwrap_or_else(|| self.previews.get(&screen.desktop)),
            self.movies
                .cover(key)
                .or_else(|| self.effects.destination(key)),
            next,
        );
        let movie = if crate::video::is_video(&path) {
            let fit = self.fits.get(key).copied().unwrap_or_default();
            match movies::Movie::open(
                screen,
                &path,
                fit,
                self.path.is_some(),
                effect.as_ref().and_then(effects::Effect::outgoing),
            ) {
                Ok(m) => Some(m),
                Err(e) => {
                    self.notice = e;
                    return false;
                }
            }
        } else {
            None
        };
        let set_now = self.path.is_some() && !effect.as_ref().is_some_and(effects::Effect::staged);
        match player.apply(screen, profile, &path, forward, set_now) {
            Ok(()) => {
                screen.desktop = path;
                self.movies.replace(key, movie);
                self.effects.start(key, effect);
                true
            }
            Err(e) => {
                self.notice = e;
                false
            }
        }
    }

    fn step(&mut self, key: &str, forward: bool) {
        if self.selected == key && self.collages.editing() {
            return;
        }
        if self.config.displays[key].collage_enabled {
            if self.config.displays[key].automatic() {
                self.advance_collage(key);
            }
            return;
        }
        if !self.config.displays[key].slides {
            return;
        }
        // A removed file or unsupported codec should not trap the slideshow
        // at the same entry. A rescan retries skipped items.
        while let Some(path) = self
            .players
            .get_mut(key)
            .unwrap()
            .step(&self.config.displays[key], forward)
        {
            if Some(&path) == self.config.displays[key].current.as_ref()
                || self.apply(key, path.clone(), forward)
            {
                break;
            }
            self.players
                .get_mut(key)
                .unwrap()
                .items
                .retain(|f| f.path != path);
        }
        if key == self.selected {
            self.reveal();
        }
    }

    fn reveal(&mut self) {
        if let Some(player) = self.players.get(&self.selected) {
            self.page = player
                .current(&self.config.displays[&self.selected])
                .unwrap_or(0)
                / PAGE_SIZE;
        }
    }

    fn slideshows(&self) -> (Vec<String>, bool) {
        let keys: Vec<_> = self
            .players
            .iter()
            .filter(|(k, p)| {
                self.screens
                    .iter()
                    .any(|s| s.key == **k && s.caps.mirror.is_none())
                    && p.active(&self.config.displays[*k])
            })
            .map(|(k, _)| k.clone())
            .collect();
        let paused = !keys.is_empty() && keys.iter().all(|k| self.config.displays[k].paused);
        (keys, paused)
    }

    fn update(&mut self) {
        self.queue_batches();
        self.sync_movies();
        let now = Instant::now();
        for (key, player) in &mut self.players {
            if (self.selected == *key && self.collages.editing())
                || self
                    .screens
                    .iter()
                    .any(|s| s.key == *key && s.caps.mirror.is_some())
            {
                player.due = None;
            } else {
                player.schedule(&self.config.displays[key], now);
            }
        }
        self.clock.stop();
        if self.editor.pending.is_none()
            && let Some(due) = self.players.values().filter_map(|p| p.due).min()
        {
            self.clock.start(
                TimerMode::SingleShot,
                due.saturating_duration_since(now),
                || with_app(App::tick),
            );
        }
        let (active, paused) = self.slideshows();
        platform::menu(paused, !active.is_empty());
        if let Some(path) = &self.path
            && let Err(e) = self.config.save(path)
        {
            self.notice = e;
        }
        self.render();
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let due: Vec<_> = self
            .players
            .iter()
            .filter(|(_, p)| p.due.is_some_and(|d| d <= now))
            .map(|(k, _)| k.clone())
            .collect();
        for key in due {
            self.step(&key, true);
        }
        self.update();
    }
}

impl App {
    fn action(&mut self, name: &str, index: i32, paths: Vec<PathBuf>) {
        let key = self.selected.clone();
        self.notice.clear();
        if name.starts_with("collage-") {
            if let Err(e) = self.collage_action(name, index, paths) {
                self.notice = e;
            }
            self.update();
            return;
        }
        if name == "show-transition" {
            self.preview_transition();
            return;
        }
        if name.starts_with("shortcut-") {
            if self.editor.pending.is_none()
                && let Err(e) = self.edit_shortcut(name)
            {
                self.notice = e;
            }
            self.update();
            return;
        }
        if name == "workspace"
            && index == 0
            && let Some(source) = self
                .screens
                .iter()
                .find(|d| d.key == self.selected)
                .and_then(|d| d.caps.mirror.clone())
        {
            self.selected = source;
            self.folder_start = 0;
            self.reveal();
        }
        if self.workspace_action(name, index) {
            self.update();
            return;
        }
        let mut rescan = false;
        match name {
            "dismiss" => {}
            "background" => self.config.quit_on_close = !self.config.quit_on_close,
            "minimize" => self.config.minimize_to_tray = !self.config.minimize_to_tray,
            "show-login" => self.config.show_on_login = !self.config.show_on_login,
            "software" => self.config.software = !self.config.software,
            #[cfg(windows)]
            "taskbar" => {
                if let Some(ui) = &self.ui {
                    let hide = !self.config.hide_taskbar;
                    match platform::window_options(ui.window(), hide) {
                        Ok(()) => self.config.hide_taskbar = hide,
                        Err(e) => self.notice = format!("Taskbar setting failed: {e}"),
                    }
                }
            }
            "login" => {
                if self.path.is_none() {
                    self.notice = "Login settings are disabled in preview mode.".into();
                } else if let Err(e) = platform::set_login(!self.login) {
                    self.notice = e;
                } else {
                    self.login = platform::login();
                }
            }
            "monitor" => {
                if let Some(d) = self.screens.get(index as usize) {
                    self.selected = if self.ui.as_ref().is_some_and(|u| u.get_workspace() == 0) {
                        d.caps.mirror.as_ref().unwrap_or(&d.key).clone()
                    } else {
                        d.key.clone()
                    };
                    self.folder_start = 0;
                    self.reveal();
                }
            }
            _ if key.is_empty() => return,
            _ if self
                .screens
                .iter()
                .any(|s| s.key == key && s.caps.mirror.is_some()) =>
            {
                self.notice = "Choose the mirror source to change its wallpaper.".into();
            }
            "page" => self.page = self.page.saturating_add_signed(index as isize),
            "folders" => {
                self.folder_start += 2;
                if self.folder_start >= self.profile(&key).folders.len() {
                    self.folder_start = 0;
                }
            }
            "add" => {
                let p = self.profile(&key);
                for path in paths {
                    if !p.folders.contains(&path) {
                        p.folders.push(path);
                        rescan = true;
                    }
                }
                self.folder_start = p.folders.len().saturating_sub(1) / 2 * 2;
            }
            "remove" => {
                let p = self.profile(&key);
                if (index as usize) < p.folders.len() {
                    p.folders.remove(index as usize);
                    self.folder_start = 0;
                    rescan = true;
                }
            }
            "choose" => {
                if let Some(path) = paths.into_iter().next()
                    && self.apply(&key, path.clone(), false)
                {
                    let p = self.profile(&key);
                    p.slides = false;
                    p.paused = false;
                    p.single = Some(path);
                    rescan = true;
                }
            }
            "single" | "slides" => {
                self.collages.cancel(&key);
                let p = self.profile(&key);
                if p.collage_enabled {
                    p.collage_enabled = false;
                    p.current = None;
                } else if p.slides == (name == "slides") {
                    return;
                }
                p.slides = name == "slides";
                p.paused = false;
                rescan = true;
            }
            "interval" => {
                if let Some(&m) = INTERVALS.get(index as usize) {
                    self.profile(&key).minutes = m;
                    self.players.get_mut(&key).unwrap().due = None;
                }
            }
            "image-fit" => {
                if let Some(&fit) = Fit::ALL.get(index as usize)
                    && let Err(e) = self.change_fit(&key, fit)
                {
                    self.notice = e;
                }
            }
            "transition" => {
                if let Some(&effect) = Transition::ALL.get(index as usize) {
                    let p = self.profile(&key);
                    if p.collage_enabled {
                        p.collage_transition = effect;
                    } else {
                        p.transition = effect;
                    }
                }
            }
            "transition-duration" => {
                if let Some(&ms) = Transition::DURATIONS.get(index as usize) {
                    let p = self.profile(&key);
                    if p.collage_enabled {
                        p.collage_ms = ms;
                    } else {
                        p.transition_ms = ms;
                    }
                }
            }
            "shuffle" => {
                let p = self.profile(&key);
                p.shuffle = !p.shuffle;
            }
            "pause" => {
                let p = self.profile(&key);
                p.paused = !p.paused;
            }
            "next" | "previous" => self.step(&key, name == "next"),
            "tile" => {
                if let Some(photo) = self.players[&key]
                    .items
                    .get(self.page * PAGE_SIZE + index as usize)
                {
                    let path = photo.path.clone();
                    if self.apply(&key, path.clone(), true) && !self.config.displays[&key].slides {
                        self.profile(&key).paused = false;
                        self.profile(&key).single = Some(path);
                        rescan = true;
                    }
                }
            }
            _ => return,
        }
        if rescan {
            self.players.insert(key, Playback::default());
            self.page = 0;
            self.rescan(true);
        }
        self.update();
    }
}
