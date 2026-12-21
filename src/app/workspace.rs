use super::{App, Display, Duration, Instant, Timer, TimerMode, view::model, with_app};
use crate::{
    WallRelay,
    layout::{self, Layout, Setup},
    platform,
};
use slint::SharedString;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Editor {
    pub draft: Layout,
    pub arrangement: Option<super::arrangement::Arrangement>,
    pub pending: Option<Preview>,
    timer: Timer,
    identify_timer: Timer,
    labels: Option<platform::Labels>,
    pub chosen: String,
    delete: String,
    #[cfg(windows)]
    reading: Option<String>,
    #[cfg(windows)]
    read_timeout: Timer,
    #[cfg(windows)]
    read_generation: super::Generation,
}
impl Editor {
    pub(super) fn dismiss_labels(&mut self) {
        #[cfg(windows)]
        {
            drop(self.read_generation.start());
            self.read_timeout.stop();
            self.reading = None;
        }
        self.identify_timer.stop();
        self.labels = None;
    }
}
pub(super) struct Preview {
    pub deadline: Instant,
    pub id: String,
    transaction: Option<platform::Transaction>,
    profile: Option<Setup>,
}

fn strings(values: impl IntoIterator<Item = String>) -> slint::ModelRc<SharedString> {
    model(values.into_iter().map(Into::into).collect())
}

impl Setup {
    // Only check the saved frame here. Folder indexing stays on the scan worker.
    fn frames(&self) -> Result<Vec<(&str, &std::path::Path)>, String> {
        if !self.layout.keys().eq(self.wallpapers.keys()) {
            return Err("Saved wallpaper assignments do not match this layout.".into());
        }
        let mut frames = Vec::new();
        for (key, p) in &self.wallpapers {
            let placement = &self.layout[key];
            if placement.mirror.is_some() {
                continue;
            }
            if !p.collage_enabled && p.slides && p.folders.iter().any(|f| !f.is_dir()) {
                return Err("A saved slideshow folder is unavailable.".into());
            }
            let file = if p.collage_enabled {
                p.current.as_ref()
            } else if p.slides {
                p.current
                    .as_ref()
                    .filter(|f| p.folders.iter().any(|dir| f.starts_with(dir)))
            } else {
                p.single.as_ref()
            };
            if let Some(file) = file {
                let (w, h) = platform::dimensions(file)
                    .ok_or("A saved wallpaper is missing or unreadable.")?;
                if w.cmp(&h) != placement.mode.width.cmp(&placement.mode.height) {
                    return Err(
                        "A saved wallpaper no longer matches the display orientation.".into(),
                    );
                }
                frames.push((key.as_str(), file.as_path()));
            }
        }
        Ok(frames)
    }
}

impl App {
    #[cfg(windows)]
    fn read_brightness(&mut self) -> Result<(), String> {
        let screen = self
            .screens
            .iter()
            .find(|s| s.key == self.selected)
            .ok_or("Display disconnected.")?;
        if self.path.is_none() || screen.builtin || screen.caps.mirror.is_some() {
            return Err("Choose an independent external monitor.".into());
        }
        if self.editor.reading.is_some() {
            return Err("A monitor query is in progress.".into());
        }
        let (x, y) = (screen.x as i32, screen.y as i32);
        self.editor.reading = Some(screen.key.clone());
        let cancelled = self.editor.read_generation.start();
        self.editor
            .read_timeout
            .start(TimerMode::SingleShot, Duration::from_secs(4), || {
                with_app(|app| {
                    drop(app.editor.read_generation.start());
                    app.editor.reading = None;
                    app.notice =
                        "The monitor did not respond. Check its DDC/CI setting or dock.".into();
                    app.render();
                })
            });
        std::thread::spawn(move || {
            let result = platform::brightness(x, y);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    if cancelled() {
                        return;
                    }
                    app.editor.read_timeout.stop();
                    if app.editor.reading.take().as_ref() == Some(&app.selected) {
                        app.notice = match result {
                            Ok((low, current, high)) => {
                                format!("Brightness {current} · Range {low}–{high} · Read only")
                            }
                            Err(e) => e,
                        };
                    }
                    app.render();
                })
            });
        });
        Ok(())
    }
    pub(super) fn identify(&mut self) -> Result<(), String> {
        if self.path.is_none() {
            return Ok(());
        }
        self.editor.dismiss_labels();
        self.editor.labels = Some(platform::identify(&self.screens).map_err(|e| e.to_string())?);
        let start = Instant::now();
        self.editor.identify_timer.start(
            TimerMode::Repeated,
            Duration::from_millis(60),
            move || {
                if start.elapsed() > Duration::from_secs(4) || platform::escape() {
                    with_app(|app| {
                        app.editor.labels = None;
                        app.editor.identify_timer.stop();
                    });
                }
            },
        );
        Ok(())
    }
    pub(super) fn connected_keys(&self) -> BTreeSet<String> {
        self.screens.iter().map(|d| d.key.clone()).collect()
    }

    pub(super) fn reconnected(&mut self, previous: BTreeSet<String>) {
        let now = self.connected_keys();
        if previous.is_empty() || now == previous || self.editor.pending.is_some() {
            return;
        }
        let mut matching = self
            .config
            .reconnect
            .iter()
            .filter(|n| {
                self.config
                    .setups
                    .get(*n)
                    .is_some_and(|s| s.layout.keys().cloned().collect::<BTreeSet<_>>() == now)
            })
            .cloned();
        let first = matching.next();
        if matching.next().is_some() {
            self.notice = "Multiple profiles match. Choose a profile manually.".into();
        } else {
            // Enumeration starts an asynchronous scan. Preview only after the
            // matching generation has finished, never while it is pending.
            self.pending_restore = first;
        }
    }

    fn modes(&self) -> (Vec<layout::Mode>, Vec<u32>) {
        let Some(s) = self.screens.iter().find(|s| s.key == self.selected) else {
            return Default::default();
        };
        let Some(p) = self.editor.draft.get(&self.selected) else {
            return Default::default();
        };
        let mut modes = layout::supported(s, p.rotation);
        for other in &self.screens {
            if let Some(member) = self.editor.draft.get(&other.key)
                && member.mirror.as_ref() == Some(&s.key)
            {
                let supported = layout::supported(other, member.rotation);
                modes.retain(|m| supported.iter().any(|v| v.size() == m.size()));
            }
        }
        let sizes: BTreeSet<_> = modes.iter().map(|m| m.size()).collect();
        let rates = modes
            .iter()
            .filter(|m| m.size() == p.mode.size())
            .map(|m| m.millihz)
            .collect();
        (sizes.into_iter().rev().collect(), rates)
    }

    pub(super) fn render_workspace(&self, ui: &WallRelay, screen: &Display) {
        let Some(p) = self.editor.draft.get(&screen.key) else {
            return;
        };
        let (sizes, rates) = self.modes();
        ui.set_display_names(strings(
            self.screens
                .iter()
                .enumerate()
                .map(|(i, s)| format!("{} · {}", i + 1, s.name)),
        ));
        ui.set_display_index(
            self.screens
                .iter()
                .position(|s| s.key == self.selected)
                .map_or(-1, |i| i as i32),
        );
        ui.set_sizes(strings(sizes.iter().map(|m| m.label(screen.caps.scale))));
        ui.set_size_index(
            sizes
                .iter()
                .position(|&s| s == p.mode.size())
                .map_or(-1, |i| i as i32),
        );
        ui.set_rates(strings(rates.iter().map(|&r| {
            layout::Mode {
                millihz: r,
                ..p.mode
            }
            .rate()
        })));
        ui.set_rate_index(
            rates
                .iter()
                .position(|&r| r == p.mode.millihz)
                .map_or(-1, |i| i as i32),
        );
        ui.set_turn_names(strings([0, 90, 180, 270].map(|angle| {
            let mode = p.mode.rotated(p.rotation, angle);
            let orientation = match mode.width.cmp(&mode.height) {
                std::cmp::Ordering::Less => "Portrait",
                std::cmp::Ordering::Greater => "Landscape",
                std::cmp::Ordering::Equal => "Square",
            };
            format!(
                "{angle}° · {orientation} · {} × {}",
                mode.width, mode.height
            )
        })));
        ui.set_turn_index((p.rotation / 90) as i32);
        ui.set_primary(p.x == 0 && p.y == 0 && p.mirror.is_none());
        #[cfg(windows)]
        ui.set_can_read_brightness(
            self.path.is_some()
                && !screen.builtin
                && screen.caps.mirror.is_none()
                && self.editor.reading.is_none(),
        );
        ui.set_coordinates(format!("X  {}     Y  {}    ·    {}°", p.x, p.y, p.rotation).into());
        let scale = screen
            .caps
            .scale
            .map(|n| format!("{n}%"))
            .unwrap_or_else(|| "Default scale".into());
        let details = [p.mode.rate(), scale, screen.caps.color.clone()];
        ui.set_mode_info(
            details
                .into_iter()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join(" · ")
                .into(),
        );
        let mut names = vec!["Extend desktop".to_string()];
        let mut selected = 0;
        for (i, s) in self.screens.iter().enumerate() {
            if s.key != self.selected {
                if p.mirror.as_ref() == Some(&s.key) {
                    selected = names.len() as i32;
                }
                names.push(format!("Mirror {} · {}", i + 1, s.name));
            }
        }
        ui.set_mirror_names(strings(names));
        ui.set_mirror_index(selected);
        let live = layout::current(&self.screens);
        ui.set_changed_layout(self.editor.draft != live);
        let mut setups = vec!["Select a saved profile".to_string()];
        setups.extend(self.config.setups.keys().cloned());
        ui.set_setup_index(
            setups
                .iter()
                .position(|k| k == &self.editor.chosen)
                .unwrap_or(0) as i32,
        );
        ui.set_setups(strings(setups));
        ui.set_restore_setup(self.config.reconnect.contains(&self.editor.chosen));
        let plan = if let Some(s) = self.config.setups.get(&self.editor.chosen) {
            let missing = s.layout.keys().filter(|k| !live.contains_key(*k)).count();
            let modified = s
                .layout
                .iter()
                .filter(|(k, v)| live.get(*k) != Some(*v))
                .count();
            format!(
                "{} screens · {} display changes · {} missing\nWallpaper and slideshow settings will follow this profile.",
                s.layout.len(),
                modified,
                missing
            )
        } else {
            "Enter a name to save your current displays and wallpapers. Select a saved profile to preview its layout before applying.".into()
        };
        ui.set_plan(plan.into());
        ui.set_countdown(self.editor.pending.as_ref().map_or(0, |p| {
            p.deadline
                .saturating_duration_since(Instant::now())
                .as_secs()
                .min(14) as i32
                + 1
        }));
    }

    fn snapshot(&self) -> Setup {
        Setup {
            layout: layout::current(&self.screens),
            wallpapers: self
                .screens
                .iter()
                .map(|s| (s.key.clone(), self.config.displays[&s.key].clone()))
                .collect(),
        }
    }

    pub(super) fn load_setup(&mut self, name: &str) -> Result<(), String> {
        if self.editor.arrangement.is_some() {
            return Err("Finish arranging displays before loading a profile.".into());
        }
        let setup = self
            .config
            .setups
            .get(name)
            .ok_or("Choose a saved profile.")?;
        self.editor.draft = setup.layout.clone();
        self.editor.chosen = name.to_string();
        if let Some(ui) = &self.ui {
            ui.set_setup_name(name.into());
        }
        Ok(())
    }

    pub(super) fn workspace_action(&mut self, name: &str, index: i32) -> bool {
        if self.editor.pending.is_some() {
            if matches!(name, "keep" | "revert") {
                self.finish_preview(name == "keep");
            }
            return true;
        }
        if name != "delete" {
            self.editor.delete.clear();
        }
        if name.starts_with("arrange") {
            if let Err(e) = self.arrange_action(name, index as usize) {
                self.notice = e;
            }
            return true;
        }
        if !matches!(
            name,
            "workspace"
                | "reset"
                | "size"
                | "rate"
                | "rotate"
                | "primary"
                | "mirror"
                | "preview"
                | "identify"
                | "brightness"
                | "load"
                | "save-setup"
                | "update-setup"
                | "rename"
                | "delete"
                | "restore-setup"
        ) {
            return false;
        }
        if let Err(e) = self.edit(name, index as usize) {
            self.notice = e;
        }
        true
    }

    fn edit(&mut self, name: &str, i: usize) -> Result<(), String> {
        let key = self.selected.clone();
        let chosen = self.editor.chosen.clone();
        let entered = self
            .ui
            .as_ref()
            .map(|u| u.get_setup_name().trim().to_string())
            .unwrap_or_default();
        let fresh = || -> Result<(), String> {
            if entered.is_empty() || entered.chars().count() > 60 {
                return Err("Use a profile name of 1–60 characters.".into());
            }
            if self.config.setups.contains_key(&entered) {
                return Err("That profile already exists. Use Update to replace it.".into());
            }
            Ok(())
        };
        match name {
            "workspace" | "reset" => {
                self.editor.draft = layout::current(&self.screens);
                self.editor.chosen.clear();
                if let Some(ui) = &self.ui {
                    ui.set_setup_name(Default::default());
                }
            }
            "save-setup" => {
                fresh()?;
                self.config.setups.insert(entered.clone(), self.snapshot());
                self.load_setup(&entered)?;
            }
            "load" => {
                if i == 0 {
                    return self.edit("reset", 0);
                }
                let name = self
                    .config
                    .setups
                    .keys()
                    .nth(i - 1)
                    .ok_or("Missing profile.")?
                    .clone();
                self.load_setup(&name)?;
            }
            "rename" => {
                fresh()?;
                let old = self
                    .config
                    .setups
                    .remove(&chosen)
                    .ok_or("Choose a profile first.")?;
                self.config.setups.insert(entered.clone(), old);
                for a in self.config.shortcuts.values_mut() {
                    if *a == super::shortcuts::Action::Profile(chosen.clone()) {
                        *a = super::shortcuts::Action::Profile(entered.clone());
                    }
                }
                for n in &mut self.config.reconnect {
                    if *n == chosen {
                        *n = entered.clone()
                    }
                }
                self.load_setup(&entered)?;
            }
            "update-setup" => {
                if chosen.is_empty() {
                    return Err("Choose a profile first.".into());
                }
                self.config.setups.insert(chosen.clone(), self.snapshot());
                self.load_setup(&chosen)?;
            }
            "delete" => {
                if chosen.is_empty() {
                    return Err("Choose a profile first.".into());
                }
                if self.editor.delete != chosen {
                    self.editor.delete = chosen;
                    return Err("Press Delete again to remove the selected profile.".into());
                }
                self.config.setups.remove(&chosen);
                self.config
                    .shortcuts
                    .retain(|_, a| !matches!(a,super::shortcuts::Action::Profile(n) if n==&chosen));
                self.sync_shortcuts();
                self.config.reconnect.retain(|n| n != &chosen);
                if self.pending_restore.as_ref() == Some(&chosen) {
                    self.pending_restore = None
                }
                self.editor.delete.clear();
                return self.edit("reset", 0);
            }
            "restore-setup" => {
                let setup = self
                    .config
                    .setups
                    .get(&chosen)
                    .ok_or("Choose a profile first.")?;
                self.pending_restore = None;
                let was = self.config.reconnect.contains(&chosen);
                self.config.reconnect.retain(|n| {
                    self.config
                        .setups
                        .get(n)
                        .is_some_and(|s| !s.layout.keys().eq(setup.layout.keys()))
                });
                if !was {
                    self.config.reconnect.push(chosen)
                }
            }
            "preview" => return self.begin_preview((!chosen.is_empty()).then_some(chosen)),
            "identify" => return self.identify(),
            #[cfg(windows)]
            "brightness" => return self.read_brightness(),
            _ => {
                let (sizes, rates) = self.modes();
                let draft = &mut self.editor.draft;
                let mut p = draft
                    .get(&key)
                    .ok_or("Select an attached display.")?
                    .clone();
                let previous_mode = p.mode;
                match name {
                    "size" => {
                        let size = *sizes.get(i).ok_or("Unsupported resolution.")?;
                        let screen = self
                            .screens
                            .iter()
                            .find(|s| s.key == key)
                            .ok_or("Disconnected.")?;
                        p.mode = layout::supported(screen, p.rotation)
                            .into_iter()
                            .filter(|m| m.size() == size)
                            .min_by_key(|m| m.millihz.abs_diff(p.mode.millihz))
                            .ok_or("Unsupported mode.")?;
                    }
                    "rate" => p.mode.millihz = *rates.get(i).ok_or("Unsupported rate.")?,
                    "rotate" => {
                        let turn = i as u32 * 90;
                        p.mode = p.mode.rotated(p.rotation, turn);
                        p.rotation = turn;
                    }
                    "primary" if p.mirror.is_some() => {
                        return Err("Choose a mirror source as the main display.".into());
                    }
                    "primary" => {
                        layout::make_main(draft, &key);
                        return Ok(());
                    }
                    "mirror" => {
                        if i == 0 {
                            if p.mirror.is_none() {
                                return Ok(());
                            }
                            p.mirror = None;
                            p.x = draft
                                .values()
                                .map(|v| v.x + v.mode.width as i32)
                                .max()
                                .unwrap_or(0);
                            p.y = 0;
                        } else {
                            let source = self
                                .screens
                                .iter()
                                .filter(|s| s.key != key)
                                .nth(i - 1)
                                .ok_or("Select a source.")?;
                            if draft.get(&source.key).is_none_or(|s| s.mirror.is_some())
                                || draft.values().any(|q| q.mirror.as_ref() == Some(&key))
                            {
                                return Err("Choose an independent source screen.".into());
                            }
                            let member = self
                                .screens
                                .iter()
                                .find(|s| s.key == key)
                                .ok_or("Display disconnected.")?;
                            let sizes = layout::supported(member, p.rotation);
                            let source_mode = draft[&source.key].mode;
                            if !sizes.iter().any(|m| m.size() == source_mode.size()) {
                                let source_modes =
                                    layout::supported(source, draft[&source.key].rotation);
                                let compatible = source_modes
                                    .iter()
                                    .rev()
                                    .find(|m| sizes.iter().any(|v| v.size() == m.size()));
                                return Err(match compatible {
                                    Some(m) => format!(
                                        "Set the source to {} before mirroring.",
                                        m.label(None)
                                    ),
                                    None => "These screens have no shared resolution.".into(),
                                });
                            }
                            if p.x == 0 && p.y == 0 {
                                layout::make_main(draft, &source.key);
                            }
                            p.mirror = Some(source.key.clone());
                        }
                    }
                    _ => return Ok(()),
                }
                draft.insert(key.clone(), p);
                if name == "rotate" {
                    layout::arrange::reconnect_after_rotation(draft, &key, previous_mode);
                }
                layout::sync_mirrors(draft);
                for member in &self.screens {
                    if let Some(q) = draft.get_mut(&member.key)
                        && q.mirror.is_some()
                        && let Some(mode) = layout::supported(member, q.rotation)
                            .into_iter()
                            .filter(|m| m.size() == q.mode.size())
                            .min_by_key(|m| m.millihz.abs_diff(q.mode.millihz))
                    {
                        q.mode = mode;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn begin_preview(&mut self, profile: Option<String>) -> Result<(), String> {
        if self.collages.editing() {
            return Err("Finish editing your collage first.".into());
        }
        if self.editor.arrangement.is_some() {
            return Err("Finish arranging displays before starting a preview.".into());
        }
        if self.editor.pending.is_some() {
            return Err("Confirm or revert the current preview first.".into());
        }
        if self.scanning {
            return Err("Wait for the current scan to finish.".into());
        }
        let setup = profile
            .map(|n| {
                self.config
                    .setups
                    .get(&n)
                    .cloned()
                    .ok_or("Unknown profile.")
            })
            .transpose()?;
        if let Some(s) = &setup {
            if self.editor.draft != s.layout {
                return Err("Select the saved profile again before applying.".into());
            }
            s.frames()?;
        }
        let changed = self.editor.draft != layout::current(&self.screens);
        if changed {
            layout::validate(&self.editor.draft, &self.screens)?;
        }
        if self.ui.is_none() || self.path.is_some() {
            self.open().map_err(|e| e.to_string())?;
        }
        if let Some(ui) = &self.ui {
            ui.set_prefs(false);
            ui.set_shortcuts(false);
        }
        if self.path.is_some() {
            let live = platform::displays()?;
            if !layout::unique_ids(&live)
                || layout::current(&live) != layout::current(&self.screens)
            {
                return Err("Displays changed. Refresh the layout.".into());
            }
            if changed {
                layout::validate(&self.editor.draft, &live)?;
            }
        }
        self.effects.finish_all()?;
        let transaction = if self.path.is_some() && changed {
            let tx = platform::Transaction::begin(&self.editor.draft)?;
            layout::verify_applied(&self.editor.draft, &platform::displays()?)?;
            Some(tx)
        } else {
            None
        };
        self.editor.pending = Some(Preview {
            id: format!("{:08x}", platform::random(1 << 30)),
            transaction,
            deadline: Instant::now() + Duration::from_secs(15),
            profile: setup,
        });
        self.clock.stop();
        self.reconnect.stop();
        self.folder_changes.stop();
        self.editor
            .timer
            .start(TimerMode::Repeated, Duration::from_millis(250), || {
                with_app(App::check_preview)
            });
        self.render();
        Ok(())
    }

    pub(super) fn check_preview(&mut self) {
        if let Some(p) = &self.editor.pending {
            if Instant::now() >= p.deadline {
                self.finish_preview(false);
            } else if let Some(ui) = &self.ui {
                ui.set_countdown(
                    (p.deadline
                        .saturating_duration_since(Instant::now())
                        .as_secs()
                        + 1)
                    .min(15) as i32,
                );
            }
        }
    }
    #[cfg(feature = "ui-test")]
    pub(super) fn expire_preview(&mut self) {
        self.editor.pending.as_mut().unwrap().deadline = Instant::now();
        self.check_preview();
    }
    #[cfg(feature = "ui-test")]
    pub(super) fn simulate_lost_photo(&mut self) {
        let saved = self
            .editor
            .pending
            .as_mut()
            .unwrap()
            .profile
            .as_mut()
            .unwrap();
        let p = saved.wallpapers.get_mut(&self.selected).unwrap();
        p.slides = false;
        p.single = Some(std::path::PathBuf::new());
    }
    pub(super) fn finish_preview(&mut self, keep: bool) {
        let Some(mut preview) = self.editor.pending.take() else {
            return;
        };
        self.editor.timer.stop();
        let keep = keep && Instant::now() < preview.deadline;
        let display_change = preview.transaction.is_some();
        let mut restore = Vec::new();
        let result = (|| -> Result<(), String> {
            if !keep {
                return preview
                    .transaction
                    .as_mut()
                    .map_or(Ok(()), |tx| tx.revert());
            }
            let frames = preview
                .profile
                .as_ref()
                .map(Setup::frames)
                .transpose()?
                .unwrap_or_default();
            if self.path.is_some() {
                let live = platform::displays()?;
                layout::verify_applied(&self.editor.draft, &live)?;
                for (key, file) in frames {
                    let old = live
                        .iter()
                        .find(|s| s.key == key)
                        .ok_or("Display disconnected.")?;
                    if old.desktop != file && !crate::video::is_video(file) {
                        restore.push((old.key.clone(), old.desktop.clone()));
                        platform::apply(key, file)?;
                    }
                }
            } else if self.connected_keys() != self.editor.draft.keys().cloned().collect() {
                return Err("Display disconnected during preview.".into());
            }
            if let Some(tx) = &mut preview.transaction {
                layout::verify_applied(&self.editor.draft, &platform::displays()?)?;
                tx.keep()?;
            }
            Ok(())
        })();
        drop(preview.transaction);
        let applied_profile = keep && result.is_ok() && preview.profile.is_some();
        match result {
            Err(e) => {
                self.notice = e;
                for (key, path) in restore.into_iter().rev() {
                    if path.as_os_str().is_empty() || platform::apply(&key, &path).is_err() {
                        self.notice
                            .push_str(" Check the wallpaper in system settings.");
                    }
                }
            }
            Ok(()) if keep => {
                if let Some(s) = preview.profile {
                    self.config.displays.extend(s.wallpapers);
                }
                if self.path.is_none() {
                    for s in &mut self.screens {
                        let p = &self.editor.draft[&s.key];
                        s.x = p.x as f32;
                        s.y = p.y as f32;
                        s.w = p.mode.width as f32;
                        s.h = p.mode.height as f32;
                        s.width = p.mode.width;
                        s.height = p.mode.height;
                        s.caps.modes = layout::supported(s, p.rotation).into_iter().collect();
                        s.caps.rotation = p.rotation;
                        s.caps.mirror = p.mirror.clone();
                        s.caps.current = p.mode;
                    }
                }
            }
            _ => {}
        }
        self.editor.chosen.clear();
        if self.path.is_some() {
            self.enumerate();
        } else {
            self.connect();
        }
        if applied_profile || !display_change {
            self.restore = false;
        }
        self.update();
    }
}
