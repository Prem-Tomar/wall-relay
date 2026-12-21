//! Positions are fractions of the desktop, so the same draft can be
//! adjusted in a resized editor and rendered at the display's pixel size.
use crate::{library::Photo, platform};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::BufWriter,
    path::{Path, PathBuf},
};
use tiny_skia::{Color, FilterQuality, Pixmap, PixmapPaint, PixmapRef, Transform};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Cell {
    pub file: PathBuf,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Cell {
    pub fn bounds(&self) -> [f32; 4] {
        [self.x, self.y, self.w, self.h]
    }
    pub fn drag(&self, dx: f32, dy: f32, resize: bool) -> Self {
        let mut next = self.clone();
        if resize {
            next.w = (self.w + dx).clamp(0.05, (1. - self.x).max(0.05));
            next.h = (self.h + dy).clamp(0.05, (1. - self.y).max(0.05));
        } else {
            next.x = (self.x + dx).clamp(0., (1. - self.w).max(0.));
            next.y = (self.y + dy).clamp(0., (1. - self.h).max(0.));
        }
        next
    }
}
#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Collage {
    pub folder: PathBuf,
    pub cells: Vec<Cell>,
    pub automatic: bool,
    pub gap: u32,
    pub cursor: usize,
}

impl Collage {
    // Cycle through every file before a repeat. Prefer files outside the
    // current group and vary the deal, even when the folder has exactly five.
    pub fn deal(&mut self, photos: &[Photo], aspect: f32) -> Result<(), String> {
        if photos.len() < 5 {
            return Err("Automatic mode needs at least 5 photos. Choose another folder or select photos manually.".into());
        }
        let n = 5 + platform::random(photos.len().min(9) - 4);
        let mut order = (0..photos.len())
            .map(|i| (i + self.cursor % photos.len()) % photos.len())
            .collect::<Vec<_>>();
        order.sort_by_key(|&i| self.cells.iter().any(|c| c.file == photos[i].path));
        self.cursor = (order[n - 1] + 1) % photos.len();
        order.truncate(n);
        for i in (1..n).rev() {
            order.swap(i, platform::random(i + 1));
        }
        if self
            .cells
            .first()
            .is_some_and(|c| c.file == photos[order[0]].path)
        {
            order.rotate_left(1);
        }
        let selected = order.iter().map(|&i| &photos[i]).collect::<Vec<_>>();
        self.cells = arrange(&selected, aspect);
        self.automatic = true;
        Ok(())
    }
    pub fn toggle(&mut self, photos: &[Photo], index: usize, aspect: f32) -> Result<(), String> {
        let photo = photos.get(index).ok_or("Choose a photo.")?;
        if let Some(i) = self.cells.iter().position(|c| c.file == photo.path) {
            self.cells.remove(i);
        } else {
            if self.cells.len() >= 24 {
                return Err("Remove a photo before adding a 25th.".into());
            }
            // Preserve a custom composition. Add the new photo on top so
            // the user can move it without rearranging any existing tile.
            let offset = 0.05 * (self.cells.len() % 6) as f32;
            let ratio = photo.width as f32 / photo.height as f32 / aspect;
            self.cells.push(Cell {
                file: photo.path.clone(),
                x: 0.16 + offset,
                y: 0.16 + offset,
                w: (0.42 * ratio).clamp(0.1, 0.5),
                h: (0.42 / ratio).clamp(0.1, 0.5),
            });
        }
        self.automatic = false;
        Ok(())
    }
    pub fn tidy(&mut self, photos: &[Photo], aspect: f32) -> Result<(), String> {
        let chosen = self
            .cells
            .iter()
            .map(|c| {
                photos
                    .iter()
                    .find(|p| p.path == c.file)
                    .ok_or("A selected photo is missing. Remove it or choose another folder.")
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.cells = arrange(&chosen, aspect);
        self.automatic = false;
        Ok(())
    }
}

// Evaluate row counts and both row directions. Each row gets proportional
// widths, then the total height is normalized. Penalize cropping and tiny cells.
fn arrange(photos: &[&Photo], aspect: f32) -> Vec<Cell> {
    let n = photos.len();
    let mut best = (f32::INFINITY, vec![]);
    for transpose in [false, true] {
        let ratio = if transpose { 1. / aspect } else { aspect };
        let widths = photos
            .iter()
            .map(|p| {
                let r = (p.width as f32 / p.height as f32).clamp(0.2, 5.);
                if transpose { 1. / r } else { r }
            })
            .collect::<Vec<_>>();
        for rows in 1..=n {
            let mut cells = Vec::with_capacity(n);
            let mut y = 0.;
            for row in 0..rows {
                let start = row * n / rows;
                let end = (row + 1) * n / rows;
                let sum = widths[start..end].iter().sum::<f32>();
                let height = ratio / sum;
                let mut x = 0.;
                for i in start..end {
                    let width = widths[i] / sum;
                    cells.push(Cell {
                        file: photos[i].path.clone(),
                        x,
                        y,
                        w: width,
                        h: height,
                    });
                    x += width;
                }
                y += height;
            }
            let mut cost = y.ln().abs();
            for c in &mut cells {
                c.y /= y;
                c.h /= y;
                cost += 0.18 * (c.w * c.h * n as f32).ln().abs() / n as f32;
                if transpose {
                    std::mem::swap(&mut c.x, &mut c.y);
                    std::mem::swap(&mut c.w, &mut c.h);
                }
            }
            if cost < best.0 {
                best = (cost, cells);
            }
        }
    }
    best.1
}

pub fn cover(src: PixmapRef<'_>, w: u32, h: u32) -> Option<Pixmap> {
    let mut dest = Pixmap::new(w, h)?;
    let scale = (w as f32 / src.width() as f32).max(h as f32 / src.height() as f32);
    let x = (w as f32 - src.width() as f32 * scale) * 0.5;
    let y = (h as f32 - src.height() as f32 * scale) * 0.5;
    dest.draw_pixmap(
        0,
        0,
        src,
        &PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..Default::default()
        },
        Transform::from_row(scale, 0., 0., scale, x, y),
        None,
    );
    Some(dest)
}

pub fn render(
    c: &Collage,
    w: u32,
    h: u32,
    out: &Path,
    cancel: &impl Fn() -> bool,
) -> Result<Pixmap, String> {
    if w == 0
        || h == 0
        || u64::from(w) * u64::from(h) > 40_000_000
        || c.cells.is_empty()
        || c.cells.len() > 24
    {
        return Err("Choose photos and a supported display size (up to 8K).".into());
    }
    let mut canvas = Pixmap::new(w, h).ok_or("Unable to create the collage.")?;
    canvas.fill(Color::from_rgba8(22, 23, 28, 255));
    let gap = (w.min(h) as f32 * c.gap.min(30) as f32 / 1000.).round() as u32;
    for cell in &c.cells {
        if cancel() {
            return Err("Cancelled".into());
        }
        let left = (cell.x * w as f32).round().clamp(0., w as f32) as u32;
        let top = (cell.y * h as f32).round().clamp(0., h as f32) as u32;
        let right = ((cell.x + cell.w) * w as f32).round().clamp(0., w as f32) as u32;
        let bottom = ((cell.y + cell.h) * h as f32).round().clamp(0., h as f32) as u32;
        let (tw, th) = (
            right.saturating_sub(left + gap),
            bottom.saturating_sub(top + gap),
        );
        if tw == 0 || th == 0 {
            return Err("A tile is too small. Resize it or reduce spacing.".into());
        }
        let pic = platform::scaled(&cell.file, (tw.max(th) * 2).min(w.max(h)).min(8192))
            .ok_or_else(|| {
                format!(
                    "Cannot open {}. Replace this photo.",
                    cell.file.file_name().unwrap_or_default().to_string_lossy()
                )
            })?;
        let src = PixmapRef::from_bytes(&pic.rgba, pic.w, pic.h).ok_or("Cannot read the photo.")?;
        let tile = cover(src, tw, th).ok_or("Cannot crop the photo.")?;
        canvas.draw_pixmap(
            (left + gap / 2) as i32,
            (top + gap / 2) as i32,
            tile.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    if cancel() {
        return Err("Cancelled".into());
    }
    let temp = out.with_extension(format!("{}.tmp", platform::random(1 << 30)));
    let write = || -> Result<(), String> {
        let file = fs::File::create(&temp).map_err(|e| e.to_string())?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer
            .write_image_data(canvas.data())
            .map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
        if cancel() {
            return Err("Cancelled".into());
        }
        fs::rename(&temp, out).map_err(|e| e.to_string())
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result.map(|_| canvas)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn photos(n: u32) -> Vec<Photo> {
        (0..n)
            .map(|i| Photo {
                path: i.to_string().into(),
                width: if i % 2 == 0 { 1600 } else { 900 },
                height: if i % 2 == 0 { 900 } else { 1600 },
            })
            .collect()
    }
    #[test]
    fn auto_deals_distinct_complete_batches() {
        let mut c = Collage::default();
        assert!(c.deal(&photos(4), 1.).is_err());
        for n in 5..=24 {
            for aspect in [0.5625, 1., 1.778] {
                let old = c.clone();
                c.deal(&photos(n), aspect).unwrap();
                assert!((5..=9).contains(&c.cells.len()));
                let mut files = std::collections::BTreeSet::new();
                let mut area = 0.;
                for tile in &c.cells {
                    assert!(files.insert(&tile.file));
                    assert!(
                        tile.w > 0.
                            && tile.h > 0.
                            && tile.x + tile.w <= 1.001
                            && tile.y + tile.h <= 1.001
                    );
                    area += tile.w * tile.h;
                    if n >= 18 {
                        assert!(!old.cells.iter().any(|p| p.file == tile.file));
                    }
                }
                assert!((area - 1.).abs() < 0.001);
            }
        }
    }
    #[test]
    fn editing_preserves_other_positions_and_turns_off_auto() {
        let mut c = Collage::default();
        let photos = photos(6);
        c.deal(&photos, 1.6).unwrap();
        let frozen = c.cells[1].clone();
        c.cells[0] = c.cells[0].drag(2., -2., false);
        assert_eq!(c.cells[0].y, 0.);
        c.cells[0] = c.cells[0].drag(2., -2., true);
        assert!(c.cells[0].w + c.cells[0].x <= 1.001);
        c.toggle(&photos, 0, 1.6).unwrap();
        assert!(!c.automatic);
        if frozen.file != photos[0].path {
            assert!(c.cells.contains(&frozen));
        }
    }
}
