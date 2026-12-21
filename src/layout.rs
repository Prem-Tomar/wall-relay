//! All edits are made to a draft. Only a validated draft reaches a platform backend.
use crate::library::{Display, Profile};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixels: Option<[u32; 2]>,
    pub millihz: u32,
}
impl Mode {
    pub fn size(self) -> Self {
        Self { millihz: 0, ..self }
    }
    pub fn label(self, scale: Option<u32>) -> String {
        let (w, h) = (self.width, self.height);
        match (self.pixels, scale) {
            (Some([x, y]), _) if (x, y) != (w, h) => format!("{w} × {h} · HiDPI {x} × {y} px"),
            (None, Some(s)) if s > 0 && s != 100 => format!(
                "{w} × {h} px · {} × {} logical",
                (w * 100 + s / 2) / s,
                (h * 100 + s / 2) / s
            ),
            _ => format!("{w} × {h} px"),
        }
    }
    pub fn rotated(mut self, from: u32, to: u32) -> Self {
        if (from / 90) % 2 != (to / 90) % 2 {
            std::mem::swap(&mut self.width, &mut self.height);
            if let Some(px) = &mut self.pixels {
                px.swap(0, 1);
            }
        }
        self
    }
    pub fn rate(self) -> String {
        if self.millihz == 0 {
            return "Default".into();
        }
        format!("{} Hz", self.millihz as f64 / 1000.)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    pub current: Mode,
    pub modes: Vec<Mode>,
    pub rotation: u32,
    pub mirror: Option<String>,
    pub color: String,
    pub scale: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub mode: Mode,
    pub rotation: u32,
    pub mirror: Option<String>,
}
pub type Layout = BTreeMap<String, Placement>;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Setup {
    pub layout: Layout,
    pub wallpapers: BTreeMap<String, Profile>,
}

pub fn current(screens: &[Display]) -> Layout {
    screens
        .iter()
        .map(|s| {
            let mode = if s.caps.current.width > 0 {
                s.caps.current
            } else {
                Mode {
                    width: s.width,
                    height: s.height,
                    pixels: None,
                    millihz: 0,
                }
            };
            (
                s.key.clone(),
                Placement {
                    x: s.x as i32,
                    y: s.y as i32,
                    mode,
                    rotation: s.caps.rotation,
                    mirror: s.caps.mirror.clone(),
                },
            )
        })
        .collect()
}

pub fn supported(screen: &Display, rotation: u32) -> BTreeSet<Mode> {
    screen
        .caps
        .modes
        .iter()
        .map(|m| m.rotated(screen.caps.rotation, rotation))
        .collect()
}

pub fn unique_ids(screens: &[Display]) -> bool {
    let mut ids = BTreeSet::new();
    screens
        .iter()
        .all(|s| !s.key.is_empty() && ids.insert(&s.key))
}

pub fn validate(layout: &Layout, screens: &[Display]) -> Result<(), String> {
    if !unique_ids(screens)
        || layout.is_empty()
        || layout.len() != screens.len()
        || screens.iter().any(|s| !layout.contains_key(&s.key))
    {
        return Err("The connected displays have changed. Review the layout again.".into());
    }
    for s in screens {
        let p = &layout[&s.key];
        if !matches!(p.rotation, 0 | 90 | 180 | 270)
            || p.x.unsigned_abs() > 100_000
            || p.y.unsigned_abs() > 100_000
            || p.mode.width == 0
            || p.mode.height == 0
            || p.mode.width > 65535
            || p.mode.height > 65535
            || !supported(s, p.rotation).contains(&p.mode)
        {
            return Err(format!("Unsupported mode or position on {}.", s.name));
        }
        if let Some(source) = &p.mirror {
            let valid = layout.get(source).is_some_and(|q| {
                q.mirror.is_none()
                    && p.x == q.x
                    && p.y == q.y
                    && p.mode.width == q.mode.width
                    && p.mode.height == q.mode.height
            });
            if !valid {
                return Err("Mirrored screens must share a source and desktop size.".into());
            }
        }
    }
    let independent: Vec<_> = layout.values().filter(|p| p.mirror.is_none()).collect();
    let main = independent
        .iter()
        .position(|p| p.x == 0 && p.y == 0)
        .ok_or("Select a main display.")?;
    let mut connected = BTreeSet::from([main]);
    let mut edges = vec![];
    for (i, a) in independent.iter().enumerate() {
        for (j, b) in independent.iter().enumerate().skip(i + 1) {
            let dx = (a.x + a.mode.width as i32).min(b.x + b.mode.width as i32) - a.x.max(b.x);
            let dy = (a.y + a.mode.height as i32).min(b.y + b.mode.height as i32) - a.y.max(b.y);
            if dx > 0 && dy > 0 {
                return Err("Displays overlap. Align their edges or use mirroring.".into());
            }
            if dx == 0 && dy > 0 || dy == 0 && dx > 0 {
                edges.push((i, j));
            }
        }
    }
    for _ in 0..independent.len() {
        for &(a, b) in &edges {
            if connected.contains(&a) || connected.contains(&b) {
                connected.extend([a, b]);
            }
        }
    }
    if connected.len() != independent.len() {
        return Err("Each screen needs a shared edge with the desktop.".into());
    }
    Ok(())
}

// A driver may round rational timing to the nearest millihertz. It must
// never substitute 60 Hz for 59.94 Hz or silently change a requested mode.
pub fn verify_applied(draft: &Layout, screens: &[Display]) -> Result<(), String> {
    let live = current(screens);
    if !unique_ids(screens) || draft.len() != live.len() {
        return Err("The display set changed during preview.".into());
    }
    for (key, p) in draft {
        let q = live
            .get(key)
            .ok_or("A display disconnected during preview.")?;
        if (p.x, p.y, p.rotation, p.mode.width, p.mode.height, &p.mirror)
            != (q.x, q.y, q.rotation, q.mode.width, q.mode.height, &q.mirror)
            || p.mode.pixels != q.mode.pixels
            || p.mode.millihz != 0 && p.mode.millihz.abs_diff(q.mode.millihz) > 1
        {
            return Err(
                "The driver substituted a different layout or mode. Restoring the previous setup."
                    .into(),
            );
        }
    }
    Ok(())
}

pub fn make_main(layout: &mut Layout, key: &str) {
    let (x, y) = (layout[key].x, layout[key].y);
    for p in layout.values_mut() {
        p.x = p.x.saturating_sub(x);
        p.y = p.y.saturating_sub(y);
    }
}

pub fn move_to(layout: &mut Layout, key: &str, x: i32, y: i32, snap: i32) {
    let p = &layout[key];
    if p.mirror.is_some() {
        return;
    }
    let main = p.x == 0 && p.y == 0;
    let (w, h) = (p.mode.width as i32, p.mode.height as i32);
    let (mut x, mut y) = (x.clamp(-100000, 100000), y.clamp(-100000, 100000));
    let (raw_x, raw_y) = (x, y);
    let (mut sx, mut sy) = (snap, snap);
    for (k, other) in layout.iter() {
        if k == key || other.mirror.is_some() {
            continue;
        }
        let (ow, oh) = (other.mode.width as i32, other.mode.height as i32);
        for v in [
            other.x - w,
            other.x + ow,
            other.x,
            other.x + ow - w,
            other.x + (ow - w) / 2,
        ] {
            if (v - raw_x).abs() < sx {
                sx = (v - raw_x).abs();
                x = v;
            }
        }
        for v in [
            other.y - h,
            other.y + oh,
            other.y,
            other.y + oh - h,
            other.y + (oh - h) / 2,
        ] {
            if (v - raw_y).abs() < sy {
                sy = (v - raw_y).abs();
                y = v;
            }
        }
    }
    let p = layout.get_mut(key).unwrap();
    p.x = x;
    p.y = y;
    if main {
        make_main(layout, key);
    }
    sync_mirrors(layout);
}

pub fn sync_mirrors(layout: &mut Layout) {
    let copy = layout.clone();
    for p in layout.values_mut() {
        if let Some(source) = p.mirror.as_ref().and_then(|k| copy.get(k)) {
            p.x = source.x;
            p.y = source.y;
            p.mode.width = source.mode.width;
            p.mode.height = source.mode.height;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn displays() -> Vec<Display> {
        (0..3)
            .map(|i| {
                let mode = Mode {
                    width: 1920,
                    height: 1080,
                    millihz: 59940,
                    pixels: None,
                };
                Display {
                    key: i.to_string(),
                    name: i.to_string(),
                    x: (i * 1920) as f32,
                    y: 0.,
                    w: 1920.,
                    h: 1080.,
                    width: 1920,
                    height: 1080,
                    builtin: false,
                    desktop: Default::default(),
                    caps: Capabilities {
                        current: mode,
                        modes: vec![mode],
                        ..Default::default()
                    },
                }
            })
            .collect()
    }
    #[test]
    fn hidpi_and_standard_sizes_survive_filtering_and_readback() {
        let mut screens = displays();
        let standard = screens[0].caps.current;
        let retina = Mode {
            pixels: Some([3840, 2160]),
            ..standard
        };
        screens[0].caps.modes.extend([
            retina,
            Mode {
                millihz: 120000,
                ..retina
            },
        ]);
        let choices: BTreeSet<_> = supported(&screens[0], 0)
            .into_iter()
            .map(Mode::size)
            .collect();
        assert_eq!(choices.len(), 2);
        assert_eq!(retina.rotated(0, 90).pixels, Some([2160, 3840]));
        assert_ne!(standard.label(None), retina.label(None));
        let mut request = current(&screens);
        request.get_mut("0").unwrap().mode = retina;
        assert!(validate(&request, &screens).is_ok());
        assert!(verify_applied(&request, &screens).is_err());
        screens[0].caps.modes.truncate(1);
        assert!(validate(&request, &screens).is_err());
    }
    #[test]
    fn stale_ids_and_unrequested_refresh_changes_are_rejected() {
        let mut screens = displays();
        let requested = current(&screens);
        screens.reverse();
        screens[0].name = screens[1].name.clone();
        assert!(verify_applied(&requested, &screens).is_ok());
        screens[0].caps.current.millihz = 60000;
        assert!(verify_applied(&requested, &screens).is_err());
        screens[0].key = screens[1].key.clone();
        assert!(!unique_ids(&screens));
        assert!(validate(&requested, &screens).is_err());
        assert_eq!(
            Mode {
                millihz: 59940,
                ..Default::default()
            }
            .rate(),
            "59.94 Hz"
        );
        assert_eq!(Mode::default().rate(), "Default");
    }
    #[test]
    fn primary_shift_snap_rotation_and_detach() {
        let screens = displays();
        let mut draft = current(&screens);
        make_main(&mut draft, "1");
        assert_eq!(draft["0"].x, -1920);
        assert!(validate(&draft, &screens).is_ok());
        move_to(&mut draft, "2", 1930, 7, 20);
        assert_eq!(draft["2"].x, 1920);
        let p = draft.get_mut("2").unwrap();
        p.rotation = 90;
        p.mode = p.mode.rotated(0, 90);
        assert!(validate(&draft, &screens).is_ok());
        assert!(validate(&draft, &screens[..2]).is_err());
        draft.get_mut("2").unwrap().mode.millihz = 240000;
        assert!(validate(&draft, &screens).is_err());
    }
    #[test]
    fn rejects_overlaps_and_gaps_but_accepts_a_mirror_pair() {
        let screens = displays();
        let mut draft = current(&screens);
        move_to(&mut draft, "2", 4200, 0, 0);
        assert!(validate(&draft, &screens).is_err());
        move_to(&mut draft, "2", 1920, 0, 0);
        assert!(validate(&draft, &screens).is_err());
        draft.get_mut("2").unwrap().mirror = Some("1".into());
        assert!(validate(&draft, &screens).is_ok());
    }
}
