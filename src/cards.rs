//! Animate the actual photo rectangles. Cut a regular wallpaper into six
//! pieces when the same transition is selected outside the collage editor.
use crate::{
    collage::{Collage, cover},
    platform,
};
use std::path::Path;
use tiny_skia::{Color, FilterQuality, IntRect, Pixmap, PixmapPaint, PixmapRef, Transform};

pub struct Deck {
    outgoing: Vec<Card>,
    incoming: Vec<Card>,
    width: u32,
    height: u32,
}
struct Card {
    image: Pixmap,
    x: f32,
    y: f32,
}

fn cut(photo: PixmapRef<'_>, layout: Option<&Collage>) -> Vec<Card> {
    let boxes = if let Some(c) = layout.filter(|c| c.automatic && (5..=9).contains(&c.cells.len()))
    {
        c.cells.iter().map(|cell| cell.bounds()).collect::<Vec<_>>()
    } else {
        (0..6)
            .map(|i| [(i % 3) as f32 / 3., (i / 3) as f32 / 2., 1. / 3., 0.5])
            .collect()
    };
    let sx = |x: f32| (x * photo.width() as f32).round() as i32;
    let sy = |y: f32| (y * photo.height() as f32).round() as i32;
    boxes
        .into_iter()
        .filter_map(|[x, y, w, h]| {
            let rect = IntRect::from_ltrb(sx(x), sy(y), sx(x + w), sy(y + h))?;
            Some(Card {
                image: photo.clone_rect(rect)?,
                x: sx(x) as f32,
                y: sy(y) as f32,
            })
        })
        .collect()
}
pub fn image(p: &Pixmap) -> slint::Image {
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(p.width(), p.height());
    buf.make_mut_bytes().copy_from_slice(p.data());
    slint::Image::from_rgba8_premultiplied(buf)
}
impl Deck {
    pub fn load(
        before: &Path,
        after: &Path,
        old: Option<&Collage>,
        new: Option<&Collage>,
        aspect: f32,
    ) -> Option<Self> {
        let w = (1024. * aspect.min(1.)).round() as u32;
        let h = (1024. / aspect.max(1.)).round() as u32;
        let read = |path: &Path| {
            let p = platform::scaled(path, 1280)?;
            cover(PixmapRef::from_bytes(&p.rgba, p.w, p.h)?, w, h)
        };
        Some(Self::new(&read(before)?, &read(after)?, old, new))
    }
    pub fn new(
        before: &Pixmap,
        after: &Pixmap,
        old: Option<&Collage>,
        new: Option<&Collage>,
    ) -> Self {
        Self {
            outgoing: cut(before.as_ref(), old),
            incoming: cut(after.as_ref(), new),
            width: before.width(),
            height: before.height(),
        }
    }
    pub fn frame(&self, t: f32) -> Pixmap {
        let mut dst = Pixmap::new(self.width, self.height).unwrap();
        dst.fill(Color::from_rgba8(22, 23, 28, 255));
        let (w, h) = (self.width as f32, self.height as f32);
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..Default::default()
        };
        // Gather, split the deck sideways, then deal the incoming cards
        // from behind it. The overlap keeps the midpoint continuous.
        for incoming in [false, true] {
            let cards = if incoming {
                &self.incoming
            } else {
                &self.outgoing
            };
            let u = if incoming { 1. - t } else { t };
            if u >= 0.6 {
                continue;
            }
            for (i, c) in cards.iter().enumerate() {
                let order = i as f32 / cards.len() as f32;
                let stagger = (order - 0.5) * 0.24;
                let f = ((u - order * 0.10) / 0.40).clamp(0., 1.);
                let f = f * f * (3. - 2. * f);
                // Deal each card separately, keeping the stack opaque.
                let opacity = ((0.60 - u - order * 0.06) * 23.).clamp(0., 1.);
                let side = if i % 2 == 0 { 1. } else { -1. };
                let split = (std::f32::consts::PI * ((u - 0.27) / 0.33).clamp(0., 1.)).sin();
                let (cw, ch) = (c.image.width() as f32, c.image.height() as f32);
                let scale = 1. + f * ((0.38 * w / cw).min(0.5 * h / ch).min(1.1) - 1.);
                let cx = (c.x + cw * 0.5) * (1. - f)
                    + w * (0.5 + stagger * 0.4 + side * split * 0.16) * f;
                let cy = (c.y + ch * 0.5) * (1. - f) + h * (0.5 + stagger * 0.28) * f;
                let angle = (stagger * 95. + side * split * 9.) * f;
                let transform = Transform::from_row(
                    scale,
                    0.,
                    0.,
                    scale,
                    cx - cw * scale / 2.,
                    cy - ch * scale / 2.,
                )
                .post_rotate_at(angle, cx, cy);
                if f > 0. && opacity > 0. {
                    let edge = w.min(h) * 0.005 * f / scale;
                    let rect =
                        tiny_skia::Rect::from_xywh(-edge, -edge, cw + 2. * edge, ch + 2. * edge)
                            .unwrap();
                    let mut trim = tiny_skia::Paint::default();
                    trim.set_color_rgba8(0, 0, 0, (95. * f * opacity) as u8);
                    dst.fill_rect(
                        rect,
                        &trim,
                        transform.post_translate(edge * scale, edge * scale * 2.),
                        None,
                    );
                    trim.set_color_rgba8(250, 248, 242, (240. * f * opacity) as u8);
                    dst.fill_rect(rect, &trim, transform, None);
                }
                let style = PixmapPaint { opacity, ..paint };
                dst.draw_pixmap(0, 0, c.image.as_ref(), &style, transform, None);
            }
        }
        dst
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deals_between_exact_frames_with_a_stack_in_between() {
        let mut a = Pixmap::new(179, 101).unwrap();
        a.fill(Color::from_rgba8(180, 75, 50, 255));
        let mut b = a.clone();
        b.fill(Color::from_rgba8(12, 175, 248, 255));
        let deck = Deck::new(&a, &b, None, None);
        assert_eq!(deck.frame(0.).data(), a.data());
        assert_eq!(deck.frame(1.).data(), b.data());
        let mid = deck.frame(0.5);
        assert_ne!(mid.pixel(90, 50), mid.pixel(0, 0));
        assert_eq!(mid.pixel(0, 0).unwrap().red(), 22);
    }
}
