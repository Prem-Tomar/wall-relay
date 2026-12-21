//! Session-scoped mailbox under the user's private app-data directory.
//! Clients atomically publish bounded JSON requests. No TCP listener or shell.
use super::{App, Duration, Timer, TimerMode, with_app};
use crate::layout;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Request {
    version: u32,
    action: String,
    name: String,
    target: String,
    options: BTreeMap<String, String>,
    dry_run: bool,
    expires: u64,
}

pub(super) struct Endpoint {
    session: PathBuf,
    dir: PathBuf,
    timer: Timer,
}
impl Endpoint {
    pub(super) fn start(base: &Path) -> std::io::Result<Self> {
        let root = base.join("commands");
        fs::create_dir_all(&root)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700))?;
        }
        let session = root.join("session");
        let id = now().to_string();
        let dir = root.join(&id);
        fs::create_dir(&dir)?;
        fs::write(&session, id)?;
        let poll = dir.clone();
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, Duration::from_millis(250), move || {
            let Ok(entries) = fs::read_dir(&poll) else {
                return;
            };
            for entry in entries
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|ext| ext == "request"))
                .take(8)
            {
                let file = entry.path();
                if !entry.file_type().is_ok_and(|t| t.is_file())
                    || !file
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .is_some_and(|v| v.len() == 32 && v.bytes().all(|b| b.is_ascii_hexdigit()))
                {
                    continue;
                }
                let mut data = vec![];
                if let Ok(f) = fs::File::open(&file)
                    && f.take(16385).read_to_end(&mut data).is_ok()
                    && fs::remove_file(&file).is_ok()
                {
                    let mut response = failure("not_running", "App not available.");
                    with_app(|app| response = app.dispatch(&data));
                    let temp = file.with_extension("writing");
                    if fs::File::create_new(&temp)
                        .and_then(|mut f| f.write_all(response.to_string().as_bytes()))
                        .is_ok()
                    {
                        let _ = fs::rename(temp, file.with_extension("response"));
                    }
                }
            }
        });
        Ok(Self {
            session,
            dir,
            timer,
        })
    }
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        self.timer.stop();
        let _ = fs::remove_file(&self.session);
        let _ = fs::remove_dir(&self.dir);
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn failure(code: &str, error: &str) -> Value {
    json!({"version":1,"code":code,"error":error})
}

fn propose(layout: &mut layout::Layout, r: &Request) -> Result<(), String> {
    let key = &r.target;
    let p = layout.get_mut(key).ok_or("Unknown display.")?;
    if p.mirror.is_some() {
        return Err("Edit the mirror source instead.".into());
    }
    let previous_mode = p.mode;
    let mut relative = None;
    for (k, v) in &r.options {
        match k.as_str() {
            "resolution" => {
                let (w, h) = v.split_once('x').ok_or("Use WIDTHxHEIGHT.")?;
                p.mode.width = w.parse().map_err(|_| "Invalid width.")?;
                p.mode.height = h.parse().map_err(|_| "Invalid height.")?;
            }
            "refresh" => {
                let hz = v.parse::<f64>().map_err(|_| "Invalid refresh rate.")?;
                if !hz.is_finite() || !(0.001..=10000.).contains(&hz) {
                    return Err("Invalid refresh rate.".into());
                }
                p.mode.millihz = (hz * 1000.).round() as u32;
            }
            "rotation" => {
                let turn = v.parse().map_err(|_| "Invalid rotation.")?;
                if !r.options.contains_key("resolution") {
                    p.mode = p.mode.rotated(p.rotation, turn);
                }
                p.rotation = turn;
            }
            "x" => p.x = v.parse().map_err(|_| "Invalid x.")?,
            "y" => p.y = v.parse().map_err(|_| "Invalid y.")?,
            "primary" if v == "true" => {}
            "primary" => return Err("Use true to make this display primary.".into()),
            "left-of" | "right-of" | "above" | "below" => {
                if relative.is_some() || v == key {
                    return Err("Choose one different reference display.".into());
                }
                relative = Some((k.as_str(), v));
            }
            _ => return Err("Unknown option.".into()),
        }
    }
    if let Some((direction, id)) = relative {
        if r.options.contains_key("x") || r.options.contains_key("y") {
            return Err("Choose either coordinates or a relative position.".into());
        }
        let other = layout.get(id).ok_or("Unknown reference display.")?.clone();
        let p = layout.get_mut(key).unwrap();
        p.x = other.x;
        p.y = other.y;
        match direction {
            "left-of" => p.x = p.x.saturating_sub(p.mode.width as i32),
            "right-of" => p.x += other.mode.width as i32,
            "above" => p.y = p.y.saturating_sub(p.mode.height as i32),
            _ => p.y += other.mode.height as i32,
        }
    }
    if relative.is_none()
        && r.options.contains_key("rotation")
        && !r.options.contains_key("resolution")
        && !r.options.contains_key("x")
        && !r.options.contains_key("y")
    {
        layout::arrange::reconnect_after_rotation(layout, key, previous_mode);
    }
    if r.options.contains_key("primary") {
        layout::make_main(layout, key);
    }
    layout::sync_mirrors(layout);
    Ok(())
}

impl App {
    pub(super) fn dispatch(&mut self, bytes: &[u8]) -> Value {
        if bytes.len() > 16384 {
            return failure("too_large", "Request exceeds 16 KiB.");
        }
        let Ok(request) = serde_json::from_slice::<Request>(bytes) else {
            return failure("malformed", "Invalid request.");
        };
        if request.version != 1 {
            return failure("version", "Unsupported protocol version.");
        }
        if request.expires < now() || request.expires > now() + 10000 {
            return failure("expired", "Request expired.");
        }
        if !matches!(
            request.action.as_str(),
            "displays list"
                | "profiles list"
                | "profiles apply"
                | "displays set"
                | "identify"
                | "keep"
                | "revert"
                | "wallpaper next"
                | "wallpaper previous"
                | "wallpaper pause"
                | "wallpaper resume"
        ) {
            return failure("unsupported", "Unknown action.");
        }
        if (request.action == "displays set"
            || request.action.starts_with("wallpaper ") && request.target != "*")
            && !self.screens.iter().any(|s| s.key == request.target)
        {
            return failure("stale_target", "Display is no longer attached.");
        }
        if request.action == "displays set" && request.options.is_empty()
            || request.action != "displays set" && !request.options.is_empty()
        {
            return failure(
                "invalid_options",
                "Display options require a displays set command.",
            );
        }
        match self.command(request) {
            Ok((message, data)) => json!({"version":1,"message":message,"data":data}),
            Err(e) => failure("rejected", &e),
        }
    }
    fn command(&mut self, r: Request) -> Result<(String, Value), String> {
        if r.version != 1 || r.expires < now() || r.expires > now() + 10000 {
            return Err("Expired or incompatible request.".into());
        }
        if r.dry_run && !matches!(r.action.as_str(), "profiles apply" | "displays set") {
            return Err("Dry run requires a layout request.".into());
        }
        match r.action.as_str() {
            "displays list" => {
                let mut text = vec![];
                let mut rows = vec![];
                for d in &self.screens {
                    let primary = d.x == 0. && d.y == 0. && d.caps.mirror.is_none();
                    text.push(format!(
                        "{}  {} × {}  {}  ({}, {})  {}  {}",
                        d.name,
                        d.width,
                        d.height,
                        d.caps.current.rate(),
                        d.x,
                        d.y,
                        if primary { "main" } else { "" },
                        d.key
                    ));
                    rows.push(json!({"id":d.key,"name":d.name,"primary":primary,"x":d.x,"y":d.y,"width":d.width,"height":d.height,"orientation":d.orientation(),"capabilities":d.caps}));
                }
                return Ok((text.join("\n"), json!(rows)));
            }
            "profiles list" => {
                let names = self.config.setups.keys().cloned().collect::<Vec<_>>();
                return Ok((names.join("\n"), json!(names)));
            }
            "keep" | "revert" => {
                let preview = self.editor.pending.as_ref().ok_or("No pending preview.")?;
                if preview.id != r.name || preview.deadline <= std::time::Instant::now() {
                    return Err("Unknown or expired preview.".into());
                }
                self.notice.clear();
                self.finish_preview(r.action == "keep");
                if !self.notice.is_empty() {
                    return Err(self.notice.clone());
                }
                return Ok(("Preview finished.".into(), json!({"ok":true})));
            }
            _ if self.editor.pending.is_some() => return Err("A preview is already active.".into()),
            "identify" => self.identify()?,
            "profiles apply" | "displays set" => {
                let mut draft = layout::current(&self.screens);
                let mut profile = None;
                if r.action == "profiles apply" {
                    let setup = self.config.setups.get(&r.name).ok_or("Unknown profile.")?;
                    draft = setup.layout.clone();
                    profile = Some(r.name);
                } else {
                    propose(&mut draft, &r)?;
                    let screen = self
                        .screens
                        .iter()
                        .find(|s| s.key == r.target)
                        .ok_or("Missing display.")?;
                    let p = draft.get_mut(&r.target).unwrap();
                    if r.options.contains_key("resolution") && p.mode.pixels.is_some() {
                        let mut matches =
                            layout::supported(screen, p.rotation)
                                .into_iter()
                                .filter(|m| {
                                    (m.width, m.height, m.millihz)
                                        == (p.mode.width, p.mode.height, p.mode.millihz)
                                });
                        let first = matches.next().ok_or("Unsupported display mode.")?;
                        if matches.next().is_some() {
                            return Err(
                                "Multiple scaling options match. Choose one in Displays.".into()
                            );
                        }
                        p.mode = first;
                    }
                }
                layout::validate(&draft, &self.screens)?;
                if r.dry_run {
                    return Ok((serde_json::to_string_pretty(&draft).unwrap(), json!(draft)));
                }
                let old = std::mem::replace(&mut self.editor.draft, draft);
                if let Err(e) = self.begin_preview(profile) {
                    self.editor.draft = old;
                    return Err(e);
                }
                let id = &self.editor.pending.as_ref().unwrap().id;
                return Ok((
                    format!(
                        "Preview {id} expires in 15 seconds. Run wallrelayctl keep {id} or wallrelayctl revert {id}."
                    ),
                    json!({"preview":id,"seconds":15}),
                ));
            }
            "wallpaper next" | "wallpaper previous" | "wallpaper pause" | "wallpaper resume" => {
                let keys = self
                    .slideshows()
                    .0
                    .into_iter()
                    .filter(|k| r.target == "*" || k == &r.target)
                    .collect::<Vec<_>>();
                if keys.is_empty() {
                    return Err("No matching active slideshow.".into());
                }
                self.notice.clear();
                for key in keys {
                    match r.action.as_str() {
                        "wallpaper pause" => self.profile(&key).paused = true,
                        "wallpaper resume" => self.profile(&key).paused = false,
                        _ => self.step(&key, r.action == "wallpaper next"),
                    }
                }
                self.update();
                if !self.notice.is_empty() {
                    return Err(self.notice.clone());
                }
            }
            _ => return Err("Unknown action.".into()),
        }
        Ok(("Done.".into(), json!({"ok":true})))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_expired_and_missing_targets_have_structured_errors() {
        let mut app = App::default();
        assert_eq!(app.dispatch(b"{")["code"], "malformed");
        assert_eq!(app.dispatch(&vec![b' '; 16385])["code"], "too_large");
        assert_eq!(app.dispatch(br#"{"version":2}"#)["code"], "version");
        assert_eq!(app.dispatch(br#"{"version":1}"#)["code"], "expired");
        for (action, code) in [
            ("wallpaper next", "stale_target"),
            ("unknown", "unsupported"),
        ] {
            let req = json!({"action":action,"version":1,"expires":now()+5000,"target":"gone"});
            assert_eq!(app.dispatch(req.to_string().as_bytes())["code"], code);
        }
    }
    #[test]
    fn invalid_requests_never_reach_the_platform() {
        let mut app = App::default();
        for (version, expires, action) in [
            (1, 0, "identify"),
            (2, now() + 5000, "identify"),
            (1, now() + 5000, "unknown"),
            (1, now() + 5000, "keep"),
            (1, now() + 5000, "profiles apply"),
        ] {
            assert!(
                app.command(Request {
                    version,
                    expires,
                    action: action.into(),
                    ..Default::default()
                })
                .is_err()
            );
        }
    }
}
