//! Edits for the arrangement screen. All coordinates are desktop pixels or
//! points. Decorations and the map's zoom never enter the saved layout.
use super::{Layout, Mode, Placement, make_main, move_to, sync_mirrors, validate_geometry};

#[derive(Clone, Copy)]
pub enum Side {
    Left,
    Right,
    Above,
    Below,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Above, Self::Below];

    // The two flush alignments and the midpoint on this edge.
    fn edge(self, p: &Placement, anchor: &Placement) -> [(i32, i32); 3] {
        let (w, h) = (p.mode.width as i32, p.mode.height as i32);
        let (aw, ah) = (anchor.mode.width as i32, anchor.mode.height as i32);
        let (x, y) = (anchor.x, anchor.y);
        let (x, y, dx, dy) = match self {
            Self::Left => (x - w, y, 0, ah - h),
            Self::Right => (x + aw, y, 0, ah - h),
            Self::Above => (x, y - h, aw - w, 0),
            Self::Below => (x, y + ah, aw - w, 0),
        };
        [(x, y), (x + dx / 2, y + dy / 2), (x + dx, y + dy)]
    }

    pub fn place(
        self,
        layout: &Layout,
        key: &str,
        reference: &str,
        alignment: usize,
    ) -> Result<Layout, String> {
        let p = layout.get(key).ok_or("Choose a display to move.")?;
        let anchor = layout.get(reference).ok_or("Choose a reference display.")?;
        if key == reference || p.mirror.is_some() || anchor.mirror.is_some() {
            return Err("Choose two independent displays.".into());
        }
        let &(x, y) = self
            .edge(p, anchor)
            .get(alignment)
            .ok_or("Choose an alignment.")?;
        placed(layout, key, x, y)
    }
}

pub fn placed(layout: &Layout, key: &str, x: i32, y: i32) -> Result<Layout, String> {
    if layout.get(key).is_none_or(|p| p.mirror.is_some()) {
        return Err("Choose an independent display.".into());
    }
    let mut candidate = layout.clone();
    move_to(&mut candidate, key, x, y);
    validate_geometry(&candidate)?;
    Ok(candidate)
}

// A quarter turn changes the occupied rectangle. Keep the original origin
// when possible. Otherwise try anchoring the opposite edge, then moving
// neighbors beyond the changed edge together. Leave complex cases to Arrange.
pub fn reconnect_after_rotation(layout: &mut Layout, key: &str, old: Mode) {
    let p = &layout[key];
    if p.mirror.is_some() || old.size() == p.mode.size() || validate_geometry(layout).is_ok() {
        return;
    }
    let (x, y) = (p.x, p.y);
    let dx = p.mode.width as i32 - old.width as i32;
    let dy = p.mode.height as i32 - old.height as i32;
    let Some((main, _)) = layout
        .iter()
        .find(|(_, q)| q.mirror.is_none() && q.x == 0 && q.y == 0)
    else {
        return;
    };
    if key != main {
        for (u, v) in [(x - dx, y), (x, y - dy), (x - dx, y - dy)] {
            if let Ok(next) = placed(layout, key, u, v) {
                *layout = next;
                return;
            }
        }
    }
    for (shift_x, shift_y) in [(dx, 0), (0, dy), (dx, dy)] {
        let mut next = layout.clone();
        for q in next.values_mut() {
            if q.x >= x + old.width as i32 {
                q.x += shift_x;
            }
            if q.y >= y + old.height as i32 {
                q.y += shift_y;
            }
        }
        make_main(&mut next, main);
        sync_mirrors(&mut next);
        if validate_geometry(&next).is_ok() {
            *layout = next;
            return;
        }
    }
}

// Project the drop onto each edge. Prefer start, center and end alignments
// inside a small on-screen radius, and keep a free offset outside that radius.
// Test the whole desktop so a third display can block a seemingly free edge.
pub fn snap(layout: &Layout, key: &str, x: i32, y: i32, radius: i32) -> Option<(i32, i32)> {
    let p = layout.get(key)?;
    if p.mirror.is_some() {
        return None;
    }
    let (x, y) = (x.clamp(-100_000, 100_000), y.clamp(-100_000, 100_000));
    let mut candidates = Vec::new();
    for (other, anchor) in layout {
        if other == key || anchor.mirror.is_some() {
            continue;
        }
        for side in Side::ALL {
            let points = side.edge(p, anchor);
            let (a, b) = points[0];
            let projected = match side {
                Side::Left | Side::Right => (a, y),
                Side::Above | Side::Below => (x, b),
            };
            // Project only onto a shared edge, never a corner or its extension.
            let (u, v) = projected;
            let (overlap_x, overlap_y) = Placement {
                x: u,
                y: v,
                ..p.clone()
            }
            .intersection(anchor);
            let on_edge = overlap_x.max(overlap_y) > 0;
            let close = points
                .iter()
                .any(|&(a, b)| (a - u).abs().max((b - v).abs()) <= radius);
            candidates.extend(points);
            if on_edge && !close {
                candidates.push(projected);
            }
        }
    }
    candidates.sort_unstable();
    candidates.dedup();
    candidates.sort_by_key(|&(a, b)| i64::from(a - x).pow(2) + i64::from(b - y).pow(2));
    candidates
        .into_iter()
        .find(|&(a, b)| placed(layout, key, a, b).is_ok())
}

// Also works on a disconnected draft after a mode or rotation change.
pub fn line_up(layout: &Layout) -> Result<Layout, String> {
    let mut order: Vec<_> = layout.iter().filter(|(_, p)| p.mirror.is_none()).collect();
    let main = order
        .iter()
        .find(|(_, p)| p.x == 0 && p.y == 0)
        .ok_or("Choose a main display.")?
        .0;
    order.sort_by_key(|(_, p)| (p.x, p.y));
    let mut result = layout.clone();
    let mut x = 0;
    for (key, screen) in order {
        let p = result.get_mut(key).unwrap();
        p.x = x;
        p.y = 0;
        x += screen.mode.width as i32;
    }
    make_main(&mut result, main);
    sync_mirrors(&mut result);
    validate_geometry(&result)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cross() -> Layout {
        [
            ("1", 0, 0, 2400),
            ("2", 3840, 240, 2160),
            ("3", -3840, 240, 2160),
            ("4", 0, -2160, 2160),
        ]
        .into_iter()
        .map(|(key, x, y, height)| {
            (
                key.to_string(),
                Placement {
                    x,
                    y,
                    mode: Mode {
                        width: 3840,
                        height,
                        millihz: 60000,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
        })
        .collect()
    }

    #[test]
    fn quarter_turns_keep_left_top_right_and_center_attached() {
        for key in ["1", "2", "3", "4"] {
            let mut layout = cross();
            layout.get_mut("4").unwrap().x = 8;
            layout.get_mut("2").unwrap().y = 239;
            let original = layout.clone();
            for angle in [90, 180, 270, 0] {
                let p = layout.get_mut(key).unwrap();
                let before = p.mode;
                p.mode = p.mode.rotated(p.rotation, angle);
                p.rotation = angle;
                reconnect_after_rotation(&mut layout, key, before);
                validate_geometry(&layout).unwrap();
                assert_eq!((layout["1"].x, layout["1"].y), (0, 0));
            }
            assert_eq!(original, layout);
        }
    }

    #[test]
    fn partial_overlap_and_gaps_snap_to_shared_edges() {
        let layout = cross();
        for x in [2950, 3839, 4010, 5100] {
            assert_eq!(snap(&layout, "2", x, 225, 60), Some((3840, 240)));
        }
        assert_eq!(snap(&layout, "4", 12, -1910, 60), Some((0, -2160)));
        assert_eq!(snap(&layout, "3", -3620, 456, 60), Some((-3840, 456)));
    }

    #[test]
    fn occupied_edges_and_disconnected_moves_leave_the_desktop_intact() {
        let layout = cross();
        assert!(Side::Above.place(&layout, "2", "1", 1).is_err());
        assert!(Side::Right.place(&layout, "1", "2", 0).is_err());
        let below = Side::Below.place(&layout, "2", "1", 1).unwrap();
        assert_eq!((below["2"].x, below["2"].y), (0, 2400));
        assert_eq!(below["4"], layout["4"]);
        for key in layout.keys() {
            for (x, y) in [(0, 0), (-9000, 3500), (1900, -1200), (4400, 2200)] {
                let (x, y) = snap(&layout, key, x, y, 60).unwrap();
                let result = placed(&layout, key, x, y).unwrap();
                assert_eq!((result["1"].x, result["1"].y), (0, 0));
            }
        }
    }

    #[test]
    fn line_up_repairs_overlaps_and_keeps_mirrors_attached() {
        let mut layout = cross();
        layout.get_mut("2").unwrap().x = 2950;
        let mut clone = layout["3"].clone();
        clone.mirror = Some("3".into());
        layout.insert("5".into(), clone);
        let row = line_up(&layout).unwrap();
        assert!(row.values().all(|p| p.y == 0));
        assert_eq!(row["1"].x, 0);
        assert_eq!(row["5"].x, row["3"].x);
        assert!(snap(&row, "5", 10, 10, 50).is_none());
    }
}
