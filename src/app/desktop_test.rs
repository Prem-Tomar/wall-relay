//! Exercise the real window, image pipeline and menu with isolated display profiles.
use super::*;
use std::cell::Cell;
use std::error::Error;

thread_local! {
    static START: Cell<Option<Instant>> = const {Cell::new(None)};
    static FIRST: Cell<Option<u128>> = const {Cell::new(None)};
}
pub(super) fn preview_ready() {
    if FIRST.get().is_none()
        && let Some(start) = START.get()
    {
        FIRST.set(Some(start.elapsed().as_millis()));
    }
}

#[cfg(windows)]
fn peak_memory() -> Option<usize> {
    use windows::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters,
            size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
        .ok()?;
    }
    Some(counters.PeakWorkingSetSize)
}
#[cfg(target_os = "macos")]
fn peak_memory() -> Option<usize> {
    unsafe extern "C" {
        fn wr_peak_memory() -> usize;
    }
    Some(unsafe { wr_peak_memory() })
}

fn screen(name: &str, x: f32, w: f32, h: f32, width: u32, height: u32, builtin: bool) -> Display {
    Display {
        key: name.into(),
        name: name.into(),
        x,
        y: 0.,
        w,
        h,
        width,
        height,
        builtin,
        desktop: Default::default(),
        caps: {
            let current = crate::layout::Mode {
                width,
                height,
                millihz: 60000,
                pixels: None,
            };
            crate::layout::Capabilities {
                current,
                modes: vec![
                    current,
                    crate::layout::Mode {
                        millihz: 120000,
                        ..current
                    },
                ],
                ..Default::default()
            }
        },
    }
}

pub fn verify(software: bool) -> Result<(), Box<dyn Error>> {
    START.set(Some(Instant::now()));
    let renderer = if software { "software" } else { "femtovg" };
    println!("Testing {renderer}");
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(renderer.into())
        .select()?;
    let _session = platform::install(true)?;
    let mut keys = BTreeSet::new();
    for d in platform::displays()? {
        if d.key.is_empty() || !keys.insert(d.key.clone()) || d.width == 0 || d.height == 0 {
            return Err("Invalid display ID or dimensions".into());
        }
        println!(
            "Attached display: {} · {} × {} ({})",
            d.name,
            d.width,
            d.height,
            d.orientation()
        );
    }
    let mut app = App {
        software,
        screens: vec![
            screen("Studio display", 0., 7680., 4320., 7680, 4320, false),
            screen("Vertical display", 7680., 4320., 7680., 4320, 7680, false),
            screen("Built-in display", -3584., 3584., 2240., 3584, 2240, true),
        ],
        ..Default::default()
    };
    let folder = PathBuf::from(std::env::var_os("WALLRELAY_FIXTURES").ok_or(
        "Set WALLRELAY_FIXTURES to a folder with at least two images of each orientation.",
    )?)
    .canonicalize()?;
    for d in &app.screens {
        let p = app.config.displays.entry(d.key.clone()).or_default();
        p.folders.push(folder.clone());
    }
    app.connect();
    platform::background();
    APP.set(Some(app));
    // Start with no windows, just like a login launch, then open from the menu.
    Timer::single_shot(Duration::from_millis(250), || super::wr_event(1));
    let check = Timer::default();
    let start = Instant::now();
    let mut step = 0;
    let last_step = if std::env::var_os("WALLRELAY_VIDEO_FIXTURE").is_some() {
        42
    } else {
        37
    };
    let mut fill_probe = None;
    let mut last = Instant::now();
    let mut slowest = Duration::ZERO;
    let mut sample_start = None;
    let mut first_batch = None;
    check.start(TimerMode::Repeated, Duration::from_millis(300), move || {
        slowest = slowest.max(last.elapsed());
        last = Instant::now();
        if start.elapsed() > Duration::from_secs(60) {
            eprintln!("Window timed out.");
            std::process::exit(1);
        }
        with_app(|app| {
            if matches!(step, 39 | 41) && app.effects.revealing(&app.selected) {
                return;
            }
            if step == 41 && app.movies.time(&app.selected).is_some_and(|t| t < 0.1) {
                return;
            }
            if step == 33
                && sample_start.get_or_insert_with(Instant::now).elapsed()
                    < Duration::from_millis(480)
            {
                return;
            }
            if step == 32
                && app.config.displays[&app.selected].automatic()
                && first_batch.get_or_insert_with(Instant::now).elapsed()
                    < Duration::from_millis(1550)
            {
                return;
            }
            if app.ui.is_none()
                || app.scanning
                || app
                    .ui
                    .as_ref()
                    .is_some_and(|ui| ui.get_draft_busy() && ui.get_editing_collage())
                || (step == 32
                    && app.notice.is_empty()
                    && app
                        .ui
                        .as_ref()
                        .is_some_and(|ui| ui.get_batch_status() == "Preparing the next batch…"))
                || app.previews.wanted.len() != app.previews.images.len()
            {
                return;
            }
            // A GPU surface exists only after the window's first paint.
            if step == 0 && fill_probe.is_none() {
                fill_probe = Some(show_fill_probe().expect("show crop test"));
                return;
            }
            let result = fill_probe
                .take()
                .map_or(Ok(()), check_fill)
                .and_then(|_| exercise(app, step));
            if let Err(e) = result {
                eprintln!("Test failed at step {step}: {e}");
                std::process::exit(1);
            }
            step += 1;
            if step > last_step {
                println!(
                    "WALLRELAY_METRICS {}",
                    serde_json::json!({
                        "renderer":renderer,"first_preview_ms":FIRST.get(),
                        "max_tick_ms":slowest.as_millis(),"peak_memory_bytes":peak_memory(),
                        "elapsed_ms":start.elapsed().as_millis(),"status":"pass"
                    })
                );
            }
        });
    });
    slint::run_event_loop_until_quit()?;
    APP.set(None);
    Ok(())
}

fn exercise(app: &mut App, step: u32) -> Result<(), Box<dyn Error>> {
    if matches!(step, 0 | 5 | 23) {
        check_windowed(app.ui.as_ref().unwrap().window())?;
    }
    if !app.notice.is_empty() {
        return Err(app.notice.clone().into());
    }
    for (key, player) in &app.players {
        if (player.items.len() < 2 && !app.config.displays[key].collage_enabled)
            || player.current(&app.config.displays[key]).is_none()
        {
            return Err(format!("Expected at least two matching images on {key}").into());
        }
    }
    if app
        .previews
        .images
        .values()
        .any(|img| img.size().width == 0 || img.size().width.max(img.size().height) > 800)
    {
        return Err("Invalid preview size".into());
    }
    if app.previews.images.len()
        > app.screens.len()
            + PAGE_SIZE
            + if app.collages.editing() {
                24 + PAGE_SIZE
            } else {
                0
            }
    {
        return Err("Unbounded preview cache".into());
    }
    let key = app.selected.clone();
    match step {
        0 => {
            app.action("monitor", 1, vec![]);
            if app.players[&app.selected].items.len() > 2 {
                app.action("tile", 2, vec![]);
            }
            app.action("monitor", 2, vec![]);
            app.action("tile", 1, vec![]);
            app.action("monitor", 0, vec![]);
        }
        1 => {
            capture(app, "landscape")?;
            use slint::Model;
            let monitor = |app: &App| app.ui.as_ref().unwrap().get_monitors().row_data(0).unwrap();
            let before = monitor(app)
                .photo
                .to_rgba8_premultiplied()
                .ok_or("Missing initial wallpaper")?;
            let first = app.config.displays[&key].current.clone();
            app.action("next", 0, vec![]);
            let start = monitor(app);
            if start.progress != 0.
                || start
                    .previous
                    .to_rgba8_premultiplied()
                    .is_none_or(|p| p.as_bytes() != before.as_bytes())
            {
                return Err(
                    "The old wallpaper must cover the new one at the start of a fade.".into(),
                );
            }
            if app.config.displays[&key].current == first {
                return Err("Next did not change the image".into());
            }
            app.action("previous", 0, vec![]);
            if app.config.displays[&key].current != first {
                return Err("Previous lost history".into());
            }
            app.action("monitor", 1, vec![]);
        }
        2 => {
            capture(app, "portrait")?;
            app.action("pause", 0, vec![]);
            if app.players[&key].due.is_some() {
                return Err("Pause left the timer armed".into());
            }
            app.action("single", 0, vec![]);
        }
        3 => {
            capture(app, "single")?;
            app.action("slides", 0, vec![]);
            app.ui.as_ref().unwrap().set_prefs(true);
        }
        4 => {
            capture(app, "settings")?;
            let ui = app.ui.as_ref().unwrap();
            ui.set_shortcuts(true);
            ui.set_shortcut_action(0);
            ui.set_shortcut_mod(0);
            ui.set_shortcut_key(8);
            app.action("shortcut-bind", 0, vec![]);
            if app.config.shortcuts.len() != 1 {
                return Err("Shortcut assignment failed".into());
            }
            capture(app, "shortcuts")?;
            app.action("shortcut-clear", 0, vec![]);
            if !app.config.shortcuts.is_empty() {
                return Err("Shortcut removal failed".into());
            }
            app.ui.as_ref().unwrap().set_shortcuts(false);
            #[cfg(windows)]
            {
                app.action("minimize", 0, vec![]);
                app.action("taskbar", 0, vec![]);
                app.action("taskbar", 0, vec![]);
                if !app.notice.is_empty() || app.config.hide_taskbar || !app.config.minimize_to_tray
                {
                    return Err("Window preferences failed".into());
                }
                app.config.quit_on_close = true;
                app.event(9);
                if app.ui.is_some() {
                    return Err("Minimize to tray did not hide the window".into());
                }
                app.event(10);
                app.config.quit_on_close = false;
            }
            app.event(3);
            if app.players.values().any(|p| p.due.is_some()) {
                return Err("Global pause failed".into());
            }
            app.ui.as_ref().unwrap().hide()?;
            app.event(8);
            app.event(1);
        }
        5 => {
            capture(app, "reopened")?;
            let ui = app.ui.as_ref().unwrap();
            ui.set_workspace(1);
            app.action("workspace", 1, vec![]);
            app.action("rate", 1, vec![]);
        }
        6 => {
            capture(app, "displays")?;
            app.action("preview", 0, vec![]);
            if app.editor.pending.is_none() {
                return Err(format!("No preview: {}", app.notice).into());
            }
        }
        7 => {
            capture(app, "confirm")?;
            app.action("revert", 0, vec![]);
            if app.editor.draft != crate::layout::current(&app.screens) {
                return Err("Failed to revert".into());
            }
            let ui = app.ui.as_ref().unwrap();
            ui.set_workspace(2);
            ui.set_setup_name("Work".into());
            app.action("save-setup", 0, vec![]);
        }
        8 => {
            capture(app, "profiles")?;
            if !app.config.setups.contains_key("Work") {
                return Err("Profile not saved".into());
            }
            app.action("preview", 0, vec![]);
            if app.editor.pending.is_none() {
                return Err("Missing profile preview".into());
            }
            app.expire_preview();
            if app.editor.pending.is_some() {
                return Err("Preview did not expire".into());
            }
        }
        9 => {
            app.action("workspace", 1, vec![]);
            app.action("rate", 1, vec![]);
            app.action("preview", 0, vec![]);
            app.action("keep", 0, vec![]);
        }
        10 => {
            if app.editor.draft[&key].mode.millihz != 120000 {
                return Err("Confirmation lost the mode".into());
            }
            let request = |action: &str| {
                serde_json::json!({"version":1,"expires":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()+5000,"action":action,"target":key,"options":{"rotation":"90"}}).to_string()
            };
            let response = app.dispatch(request("displays set").as_bytes());
            if response["data"]["preview"].is_null() {
                return Err(format!("Missing command preview {response}").into());
            }
            // The client exits without confirmation.
            app.expire_preview();
        }
        11 => {
            if app.editor.pending.is_some() || app.editor.draft[&key].rotation != 0 {
                return Err("Client disconnect failed to recover".into());
            }
            let previous = app.connected_keys();
            app.config.reconnect.push("Work".into());
            let absent = app.screens.pop().unwrap();
            app.reconnected(previous);
            if app.pending_restore.is_some() {
                return Err("Restored a partial dock".into());
            }
            let before = app.connected_keys();
            app.screens.push(absent);
            app.screens.reverse();
            app.reconnected(before);
            app.connect();
        }
        12 => {
            if app.editor.pending.is_none() {
                return Err("Reconnect preview missing".into());
            }
            app.action("revert", 0, vec![]);
        }
        13 => {
            app.ui.as_ref().unwrap().set_setup_name("Gaming".into());
            app.action("save-setup", 0, vec![]);
            app.load_setup("Work")?;
            app.begin_preview(Some("Work".into()))?;
            app.simulate_lost_photo();
            app.action("keep", 0, vec![]);
            if !app.notice.contains("unreadable") || !app.config.displays[&key].slides {
                return Err("Missing image was accepted during confirmation".into());
            }
            app.notice.clear();
        }
        14..=16 => {
            let expected = if step == 15 { 60000 } else { 120000 };
            if app.editor.draft[&key].mode.millihz != expected {
                return Err("Unexpected mode while switching profiles".into());
            }
            let name = if step == 15 { "Gaming" } else { "Work" };
            app.load_setup(name)?;
            app.begin_preview(Some(name.into()))?;
            app.action("keep", 0, vec![]);
        }
        17 => {
            if app.editor.draft[&key].mode.millihz != 60000 {
                return Err("Returning to Work lost the original mode".into());
            }
            // Enumeration was reversed at reconnect. Mirror the laptop to the
            // studio display and leave the portrait screen independent.
            app.ui.as_ref().unwrap().set_workspace(1);
            app.action("workspace", 1, vec![]);
            app.action("monitor", 0, vec![]);
            app.action("mirror", 2, vec![]);
            if app.notice.is_empty() || app.editor.draft[&app.selected].mirror.is_some() {
                return Err("Incompatible mirror was accepted".into());
            }
            let mode = app.screens[2].caps.current;
            app.screens[0].caps.modes.push(mode);
            app.action("mirror", 2, vec![]);
            app.action("preview", 0, vec![]);
            if app.editor.pending.is_none()
                || app.editor.draft[&app.selected].mirror.as_ref() != Some(&app.screens[2].key)
            {
                return Err(format!("Mirror preview failed: {}", app.notice).into());
            }
            app.action("revert", 0, vec![]);
            app.action("monitor", 1, vec![]);
        }
        18 => {
            app.action("rotate", 1, vec![]);
            app.action("preview", 0, vec![]);
            app.action("keep", 0, vec![]);
        }
        19 => {
            if app.editor.draft[&key].rotation != 90
                || app.players[&key].items.iter().any(|p| p.width <= p.height)
            {
                return Err("Rotated screen has stale wallpapers".into());
            }
            let folders = app.config.displays[&key].folders.clone();
            app.screens = vec![
                screen("NE180QA1-MM0", 0., 3840., 2400., 3840, 2400, true),
                screen("DELL U2725QE", 3840., 3840., 2160., 3840, 2160, false),
                screen("DELL U2723QE", -3840., 3840., 2160., 3840, 2160, false),
                screen("PG32UCDM", 0., 3840., 2160., 3840, 2160, false),
            ];
            app.screens[1].y = 240.;
            app.screens[2].y = 240.;
            app.screens[3].y = -2160.;
            for screen in &app.screens {
                app.config
                    .displays
                    .entry(screen.key.clone())
                    .or_default()
                    .folders = folders.clone();
            }
            app.connect();
        }
        20 => {
            for i in 0..4 {
                app.action("monitor", i, vec![]);
                app.action(
                    "tile",
                    i % app.players[&app.selected].items.len() as i32,
                    vec![],
                );
            }
        }
        21 => {
            use slint::Model;
            let ui = app.ui.as_ref().unwrap();
            let rows = ui.get_monitors().iter().map(|m| m.row).collect::<Vec<_>>();
            if ui.get_gutters() != 1 || rows != [0.5, 0.5, 0.5, -0.5] {
                return Err("Stacked displays lost space for their labels.".into());
            }
            capture(app, "stacked")?;
            app.action("monitor", 1, vec![]);
        }
        22 => {
            // Open Arrange after the selected display has been drawn in Displays.
            // Switching both in the same frame can mask a selector reset.
            let ui = app.ui.as_ref().unwrap().clone_strong();
            if ui.get_display_index() != 1 {
                return Err("Displays lost the selected monitor".into());
            }
            Timer::single_shot(Duration::ZERO, move || click_arrange(ui.window()));
        }
        23 => {
            use slint::Model;
            let ui = app.ui.as_ref().unwrap();
            if ui.get_display_index() != 1
                || ui.get_reference_index() != 0
                || ui.get_alignment_index() != 1
                || !ui.get_monitors().row_data(1).is_some_and(|m| m.active)
            {
                return Err("Arrange selectors disagree with the highlighted display".into());
            }
            if !ui.get_arranging()
                || !ui.get_connected()
                || ui.get_free_edges().iter().collect::<Vec<_>>() != [false, true, false, true]
                || ui.get_free_nudges().iter().collect::<Vec<_>>() != [false, true, true, false]
            {
                return Err("Occupied edges were offered as placement targets".into());
            }
            capture(app, "arrange")?;
            let ui = ui.clone_strong();
            Timer::single_shot(Duration::ZERO, move || drag_over_laptop(ui.window()));
        }
        24 => {
            let p = &app.editor.draft["DELL U2725QE"];
            if (p.x, p.y) != (3840, 0) || !app.ui.as_ref().unwrap().get_can_undo() {
                return Err(
                    format!("Drop failed to snap at the top right: {}, {}", p.x, p.y).into(),
                );
            }
            app.action("arrange-undo", 0, vec![]);
            if app.editor.draft != crate::layout::current(&app.screens) {
                return Err("Undo lost a previous position".into());
            }
            app.action("arrange-row", 0, vec![]);
            app.action("arrange-cancel", 0, vec![]);
            if app.editor.draft != crate::layout::current(&app.screens) {
                return Err("Cancel kept an unconfirmed move".into());
            }
            app.action("arrange", 0, vec![]);
            app.action("arrange-place", 3, vec![]);
            app.action("arrange-nudge", 0, vec![]);
            app.action("arrange-done", 0, vec![]);
            let p = &app.editor.draft["DELL U2725QE"];
            if (p.x, p.y) != (-1, 2400) || app.editor.pending.is_some() || app.screens[1].x != 3840.
            {
                return Err("Done should only stage the new position.".into());
            }
            app.action("preview", 0, vec![]);
            if app.editor.pending.is_none() {
                return Err("Arrangement could not be previewed".into());
            }
            app.action("revert", 0, vec![]);
        }
        25 => {
            if app.editor.draft != crate::layout::current(&app.screens) || app.screens[1].x != 3840.
            {
                return Err("Arrangement was not restored".into());
            }
            #[cfg(windows)]
            {
                let ui = app.ui.as_ref().unwrap().clone_strong();
                Timer::single_shot(Duration::ZERO, move || select_portrait(ui.window()));
            }
        }
        26 => {
            #[cfg(windows)]
            {
                use slint::Model;
                let ui = app.ui.as_ref().unwrap();
                let tile = ui.get_monitors().row_data(1).ok_or("Missing tile")?;
                let p = &app.editor.draft["DELL U2725QE"];
                if (p.rotation, p.mode.width, p.mode.height) != (90, 2160, 3840)
                    || (tile.w, tile.h) != (2160., 3840.)
                    || ui.get_turn_index() != 1
                    || !ui.get_connected()
                    || !ui.get_changed_layout()
                {
                    return Err(format!("Expected a portrait draft, got {p:?}").into());
                }
                capture(app, "rotation")?;
                let ui = ui.clone_strong();
                Timer::single_shot(Duration::ZERO, move || {
                    let w = ui.window();
                    let size = w.size().to_logical(w.scale_factor());
                    click_at(w, size.width - 98., size.height - 42.);
                });
            }
        }
        27 => {
            #[cfg(windows)]
            {
                let ui = app.ui.as_ref().unwrap().clone_strong();
                if app.editor.pending.is_none() || !(1..=15).contains(&ui.get_countdown()) {
                    return Err("Apply changes did not start the confirmation countdown".into());
                }
                capture(app, "rotation-confirm")?;
                Timer::single_shot(Duration::ZERO, move || {
                    let w = ui.window();
                    let size = w.size().to_logical(w.scale_factor());
                    click_at(w, size.width / 2. + 92., size.height / 2. + 38.);
                });
            }
        }
        28 => {
            #[cfg(windows)]
            {
                let d = &app.screens[1];
                if app.editor.pending.is_some()
                    || app.ui.as_ref().unwrap().get_countdown() != 0
                    || (d.caps.rotation, d.width, d.height) != (90, 2160, 3840)
                    || app.editor.draft != crate::layout::current(&app.screens)
                {
                    return Err("Keep changes did not retain the selected portrait mode".into());
                }
            }
            let ui = app.ui.as_ref().unwrap().clone_strong();
            ui.set_workspace(0);
            app.action("workspace", 0, vec![]);
            app.action("monitor", 0, vec![]);
            app.screens[0].width = 1280;
            app.screens[0].height = 720;
            Timer::single_shot(Duration::ZERO, move || {
                use slint::platform::{Key, WindowEvent};
                let w = ui.window();
                click_display_control(w, 245., 210.);
                for key in [Key::DownArrow, Key::Return] {
                    w.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
                    w.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
                }
            });
        }
        29 => {
            let ui = app.ui.as_ref().unwrap().clone_strong();
            if ui.get_fit_index() != 1 {
                return Err("Clicking Image fit did not select Fit".into());
            }
            Timer::single_shot(Duration::ZERO, move || {
                click_display_control(ui.window(), 266., 85.)
            });
        }
        30 => {
            use slint::Model;
            let ui = app.ui.as_ref().unwrap();
            if !ui.get_editing_collage()
                || !ui.get_draft_auto()
                || !(5..=9).contains(&ui.get_pieces().row_count())
            {
                return Err("Automatic collage was not composed".into());
            }
            capture(app, "collage")?;
            app.action("collage-auto", 0, vec![]);
            app.action("collage-gap", 10, vec![]);
        }
        31 => app.action("collage-apply", 0, vec![]),
        32 => {
            let p = &app.config.displays[&key];
            if !p.automatic()
                || p.collage_transition != Transition::Cards
                || app.players[&key].due.is_none()
            {
                return Err("Automatic collage did not start".into());
            }
            let old = p.current.clone();
            let old_cells = p.collage.as_ref().unwrap().cells.clone();
            capture(app, "automatic")?;
            app.action("next", 0, vec![]);
            let new = &app.config.displays[&key];
            if new.current == old || new.collage.as_ref().unwrap().cells == old_cells {
                return Err("Automatic batch did not advance".into());
            }
            app.action("show-transition", 0, vec![]);
        }
        33 => {
            capture(app, "transition")?;
            app.ui.as_ref().unwrap().set_show_sample(false);
            app.action("collage-open", 0, vec![]);
        }
        34 => {
            use slint::Model;
            let ui = app.ui.as_ref().unwrap().clone_strong();
            let p = ui.get_pieces().row_data(0).unwrap();
            Timer::single_shot(Duration::ZERO, move || {
                use slint::{
                    LogicalPosition,
                    platform::{PointerEventButton, WindowEvent},
                };
                let w = ui.window();
                let size = w.size().to_logical(w.scale_factor());
                let width = (size.width - 288.).min((size.height - 288.) * ui.get_canvas_ratio());
                let height = width / ui.get_canvas_ratio();
                let position = LogicalPosition::new(
                    240. + (size.width - 240. - width) / 2. + p.fw * width / 2.,
                    142. + (size.height - 288. - height) / 2. + p.fh * height / 2.,
                );
                let button = PointerEventButton::Left;
                w.dispatch_event(WindowEvent::PointerMoved { position });
                w.dispatch_event(WindowEvent::PointerPressed { position, button });
                let position = LogicalPosition::new(position.x + 24., position.y + 18.);
                w.dispatch_event(WindowEvent::PointerMoved { position });
                w.dispatch_event(WindowEvent::PointerReleased { position, button });
            });
        }
        35 => {
            use slint::Model;
            let ui = app.ui.as_ref().unwrap();
            let p = ui.get_pieces().row_data(0).unwrap();
            if ui.get_draft_auto() || !p.active || (p.left == 0. && p.top == 0.) {
                return Err("Dragging a photo did not fix the draft".into());
            }
            let (x, y) = (p.left + p.fw, p.top + p.fh);
            app.collage_pointer(0, x, y, 0.02, 0.02);
            app.collage_pointer(2, x - 0.03, y - 0.03, 0.02, 0.02);
            if app
                .ui
                .as_ref()
                .unwrap()
                .get_pieces()
                .row_data(0)
                .unwrap()
                .fw
                >= p.fw
            {
                return Err("Resize handle did not change the photo".into());
            }
            capture(app, "manual")?;
            app.action("collage-apply", 0, vec![]);
        }
        36 => {
            let p = &app.config.displays[&key];
            let saved = p.collage.clone();
            if !p.collage_enabled || p.automatic() || app.players[&key].due.is_some() {
                return Err("Manual collage is still cycling".into());
            }
            app.action("next", 0, vec![]);
            app.event(2);
            if app.config.displays[&key].collage != saved {
                return Err("Manual photos changed".into());
            }
            app.action("collage-open", 0, vec![]);
        }
        37 => {
            if app.ui.as_ref().unwrap().get_draft_auto() {
                return Err("Reopening a fixed layout changed it".into());
            }
            app.action("collage-cancel", 0, vec![]);
            println!(
                "Verified playback, display editing, profiles, image fit, transitions, automatic batches, drag, resize and fixed collages."
            );
            if let Some(file) = std::env::var_os("WALLRELAY_VIDEO_FIXTURE") {
                let file = PathBuf::from(file).canonicalize()?;
                let folder = file.parent().unwrap().to_owned();
                let mut skipped = 0;
                let photos = library::folder_images(&folder, || false, &mut skipped).unwrap();
                if skipped != 0
                    || photos.len() != 2
                    || photos.iter().any(|f| crate::video::is_video(&f.path))
                {
                    return Err("Collage included a clip or missed a photo".into());
                }
                *app.profile(&key) = library::Profile {
                    folders: vec![folder],
                    shuffle: false,
                    ..Default::default()
                };
                app.rescan(true);
            } else {
                slint::quit_event_loop()?;
            }
        }
        38 => {
            use slint::Model;
            let ui = app.ui.as_ref().unwrap();
            if ui.get_total() != 3
                || !ui.get_tiles().row_data(1).unwrap().video
                || app.players[&key].due.is_none()
            {
                return Err("Mixed folder did not start with a timed photo and video badge".into());
            }
            app.action("next", 0, vec![]);
            if !app.movies.contains(&key)
                || app.players[&key].due.is_some()
                || !app.effects.revealing(&key)
            {
                return Err("Video did not replace the photo timer".into());
            }
            app.action("pause", 0, vec![]);
        }
        39 => {
            if !app.ui.as_ref().unwrap().get_video_active()
                || !app.config.displays[&key].paused
                || app.movies.time(&key) != Some(0.)
            {
                return Err("Pausing the video failed".into());
            }
            capture(app, "mixed")?;
            app.action("pause", 0, vec![]);
            test_in_tray(app);
        }
        40 => {
            let p = &app.config.displays[&key];
            if app.players[&key].current(p) != Some(2)
                || app.movies.contains(&key)
                || app.players[&key].due.is_none()
            {
                return Err("Clip did not finish once and advance in the tray".into());
            }
            app.action("next", 0, vec![]);
            if app.players[&key].current(&app.config.displays[&key]) != Some(0) {
                return Err("Mixed playlist did not wrap".into());
            }
            let video = app.players[&key].items[1].path.clone();
            app.action("choose", 0, vec![video]);
        }
        41 => {
            if app.config.displays[&key].slides || !app.movies.contains(&key) {
                return Err("Single video selection failed".into());
            }
            test_in_tray(app);
        }
        42 => {
            if !app.movies.looped(&key) || app.players[&key].due.is_some() {
                return Err("Single video did not loop".into());
            }
            println!(
                "Verified mixed media scan, photo-only collage, pause, tray playback, end of video, ordered wrap and single video looping."
            );
            slint::quit_event_loop()?;
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn test_in_tray(app: &mut App) {
    app.event(8);
    assert!(app.ui.is_none());
    Timer::single_shot(Duration::from_millis(1550), || super::wr_event(1));
}

// Check the main window, a fresh tray restore and the Arrange screen.
fn check_windowed(window: &slint::Window) -> Result<(), Box<dyn Error>> {
    use slint::winit_030::{WinitWindowAccessor, winit::window::WindowButtons};
    let controls =
        window.with_winit_window(|native| (native.is_resizable(), native.enabled_buttons()));
    if controls != Some((true, WindowButtons::MINIMIZE | WindowButtons::CLOSE))
        || window.is_maximized()
        || window.is_fullscreen()
    {
        return Err(format!(
            "Unexpected controls {controls:?}, maximized {}, full screen {}",
            window.is_maximized(),
            window.is_fullscreen()
        )
        .into());
    }
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::{
            Foundation::{HWND, WPARAM},
            UI::WindowsAndMessaging::*,
        };
        let handle = window.window_handle();
        let RawWindowHandle::Win32(raw) = handle.window_handle()?.as_raw() else {
            return Err("Expected a Windows window handle.".into());
        };
        let hwnd = HWND(raw.hwnd.get() as _);
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            if style & WS_MAXIMIZEBOX.0 != 0
                || style & WS_THICKFRAME.0 == 0
                || style & WS_MINIMIZEBOX.0 == 0
            {
                return Err(format!("Unexpected Windows title bar flags {style:#x}.").into());
            }
            for (message, command) in [
                (WM_SYSCOMMAND, SC_MAXIMIZE),
                (WM_NCLBUTTONDBLCLK, HTCAPTION),
            ] {
                let _ = SendMessageW(hwnd, message, Some(WPARAM(command as usize)), None);
                if IsZoomed(hwnd).as_bool() {
                    return Err(format!("Maximize accepted via message {message:#x}.").into());
                }
            }
        }
    }
    Ok(())
}

// Dispatch pointer events outside with_app because they call back into App.
fn click_arrange(window: &slint::Window) {
    click_display_control(window, 150., 153.);
}

#[cfg(windows)]
fn select_portrait(window: &slint::Window) {
    use slint::platform::{Key, WindowEvent};
    click_display_control(window, 620., 170.);
    for key in [Key::DownArrow, Key::Return] {
        window.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    }
}

fn click_display_control(window: &slint::Window, x: f32, y: f32) {
    let size = window.size().to_logical(window.scale_factor());
    let section = (size.height * 0.49).min(size.height - 338.);
    click_at(window, x, section + y);
}

fn click_at(window: &slint::Window, x: f32, y: f32) {
    use slint::{
        LogicalPosition,
        platform::{PointerEventButton, WindowEvent},
    };
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
}

// Drop the external display 890 desktop pixels inside the laptop.
fn drag_over_laptop(window: &slint::Window) {
    use slint::{
        LogicalPosition,
        platform::{PointerEventButton, WindowEvent},
    };
    let size = window.size().to_logical(window.scale_factor());
    let canvas_height = size.height - 72. - 162.;
    let zoom = ((size.width - 116.) / 11520.).min((canvas_height - 80.) / 4560.);
    let center = LogicalPosition::new(
        size.width / 2. + 3840. * zoom,
        72. + canvas_height / 2. + 1200. * zoom,
    );
    let position = LogicalPosition::new(center.x - 890. * zoom, center.y - 240. * zoom);
    let button = PointerEventButton::Left;
    window.dispatch_event(WindowEvent::PointerPressed {
        position: center,
        button,
    });
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
}

fn capture(app: &App, name: &str) -> Result<(), Box<dyn Error>> {
    let image = app
        .ui
        .as_ref()
        .ok_or("No window")?
        .window()
        .take_snapshot()?;
    let folder = PathBuf::from("target/ui-test");
    std::fs::create_dir_all(&folder)?;
    let file = std::fs::File::create(folder.join(format!("{name}.png")))?;
    let mut encoder =
        png::Encoder::new(std::io::BufWriter::new(file), image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(image.as_bytes())?;
    Ok(())
}

// 16:9 source in a 16:10 frame. A correct center crop removes both red
// margins. The blue band must occupy 40 / 144 of the visible width.
slint::slint! {
    #[edition = "1.19"]
    export component FillProbe inherits Window {
        title: "WallRelay · Fill test";
        width:320px; height:200px;
        in property <image> pattern;
        Image {width:100%; height:100%; source:root.pattern; image-fit:cover;}
    }
}
fn show_fill_probe() -> Result<FillProbe, Box<dyn Error>> {
    let probe = FillProbe::new()?;
    let mut pattern = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(160, 90);
    for (i, px) in pattern.make_mut_bytes().chunks_exact_mut(4).enumerate() {
        let color = match i % 160 {
            0..=5 | 154..=159 => [255, 0, 0, 255],
            60..=99 => [0, 0, 255, 255],
            _ => [0, 255, 0, 255],
        };
        px.copy_from_slice(&color);
    }
    probe.set_pattern(slint::Image::from_rgba8(pattern));
    probe.show()?;
    Ok(probe)
}
fn check_fill(probe: FillProbe) -> Result<(), Box<dyn Error>> {
    let image = probe.window().take_snapshot()?;
    probe.hide()?;
    let width = image.width() as usize;
    let height = image.height() as usize;
    if width < 4 || height < 4 {
        return Err("No crop sample".into());
    }
    for y in [2, height / 2, height - 3] {
        let line = &image.as_bytes()[y * width * 4..(y + 1) * width * 4];
        for x in [2, width - 3] {
            if line[4 * x + 1] < 200 {
                return Err("Fill left a margin or stretched the image".into());
            }
        }
        let blue = line.chunks_exact(4).filter(|p| p[2] > 128).count();
        if (blue as f32 / width as f32 - 40. / 144.).abs() > 0.012 {
            return Err("Fill changed the image proportions".into());
        }
    }
    Ok(())
}
