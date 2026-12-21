//! The desktop and preview share a normalized, even-odd clipping path.
use serde::{Deserialize, Serialize};
use std::f32::consts::{FRAC_PI_2, TAU};
use tiny_skia::{FillRule, Mask, PathBuilder, Transform};

macro_rules! effects {
    ($($kind:ident => $label:literal),+ $(,)?) => {
        #[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all="snake_case")]
        #[repr(i32)]
        pub enum Transition { $($kind),+ }
        impl Transition {
            pub const ALL: &'static [Self] = &[$(Self::$kind),+];
            pub const NAMES: &'static [&'static str] = &[$($label),+];
        }
    }
}
effects! {
    Instant=>"Instant", Random=>"Random", Crossfade=>"Crossfade", Cards=>"Card shuffle",
    FadeSlow=>"Slow fade", FadeQuick=>"Quick fade",
    WipeLeft=>"Wipe left", WipeRight=>"Wipe right", WipeUp=>"Wipe up", WipeDown=>"Wipe down",
    FromTL=>"From top left", FromTR=>"From top right", FromBL=>"From bottom left", FromBR=>"From bottom right",
    SplitX=>"Open sideways", SplitY=>"Open vertically", CloseX=>"Close sideways", CloseY=>"Close vertically",
    IrisOut=>"Iris out", IrisIn=>"Iris in", BoxOut=>"Box out", BoxIn=>"Box in",
    DiamondOut=>"Diamond out", DiamondIn=>"Diamond in",
    Clock=>"Clockwise", CounterClock=>"Counterclockwise", Fan=>"Fan", Pinwheel=>"Pinwheel", Star=>"Eight blades",
    BlindsX=>"Vertical blinds", BlindsY=>"Horizontal blinds",
    CombX=>"Comb across", CombY=>"Comb down", BarsX=>"Vertical bars", BarsY=>"Horizontal bars",
    Cascade=>"Cascade", Rain=>"Rain", Rising=>"Rising bars",
    Tiles=>"Tiles", Checker=>"Checkerboard", Mosaic=>"Mosaic", Scatter=>"Scatter", Ripple=>"Ripple", Wave=>"Diagonal wave",
    Zigzag=>"Zigzag", Saw=>"Sawtooth",
}
impl Transition {
    pub const DURATIONS: [u32; 8] = [300, 600, 1000, 1500, 2000, 3000, 4000, 5000];
    pub fn resolve(self) -> Self {
        if self == Self::Random {
            Self::ALL[2 + crate::platform::random(Self::ALL.len() - 2)]
        } else {
            self
        }
    }

    pub fn frame(self, t: f32, aspect: f32) -> Frame {
        use Transition::*;
        let t = t.clamp(0., 1.);
        if t >= 1. || self == Instant {
            return Frame::fade(0.);
        }
        if t <= 0. {
            return Frame::fade(1.);
        }
        let mut f = Frame::fade(1.);
        let a = 1. - t;
        match self {
            Instant => unreachable!(),
            Random | Crossfade | Cards => f.alpha = a,
            FadeSlow => f.alpha = 1. - t * t,
            FadeQuick => f.alpha = a * a,
            WipeLeft => f.rect(0., 0., a, 1.),
            WipeRight => f.rect(t, 0., 1., 1.),
            WipeUp => f.rect(0., 0., 1., a),
            WipeDown => f.rect(0., t, 1., 1.),
            FromTL | FromTR | FromBL | FromBR => {
                f.full();
                let d = t * 2.;
                f.polygon([[0., 0.], [d, 0.], [0., d]].map(|[x, y]| {
                    [
                        if matches!(self, FromTR | FromBR) {
                            1. - x
                        } else {
                            x
                        },
                        if matches!(self, FromBL | FromBR) {
                            1. - y
                        } else {
                            y
                        },
                    ]
                }));
            }
            SplitX | SplitY | CloseX | CloseY => {
                let open = matches!(self, SplitX | SplitY);
                if open {
                    f.full();
                }
                let r = if open { t } else { a } * 0.5;
                if matches!(self, SplitX | CloseX) {
                    f.rect(0.5 - r, 0., 0.5 + r, 1.)
                } else {
                    f.rect(0., 0.5 - r, 1., 0.5 + r)
                }
            }
            IrisOut | IrisIn | BoxOut | BoxIn | DiamondOut | DiamondIn => {
                let out = matches!(self, IrisOut | BoxOut | DiamondOut);
                if out {
                    f.full();
                }
                let r = if out { t } else { a };
                if matches!(self, IrisOut | IrisIn) {
                    let radius = (1. + aspect * aspect).sqrt() * 0.501 * r;
                    f.polygon((0..96).map(|i| {
                        let angle = TAU * i as f32 / 96.;
                        [
                            0.5 + radius * angle.cos() / aspect,
                            0.5 + radius * angle.sin(),
                        ]
                    }));
                } else if matches!(self, BoxOut | BoxIn) {
                    f.rect(0.5 - r / 2., 0.5 - r / 2., 0.5 + r / 2., 0.5 + r / 2.);
                } else {
                    f.polygon([
                        [0.5, 0.5 - r],
                        [0.5 + r, 0.5],
                        [0.5, 0.5 + r],
                        [0.5 - r, 0.5],
                    ]);
                }
            }
            Clock | CounterClock | Fan | Pinwheel | Star => {
                let n = match self {
                    Fan => 2,
                    Pinwheel => 4,
                    Star => 8,
                    _ => 1,
                };
                let sign = if self == CounterClock { -1. } else { 1. };
                f.full();
                for i in 0..n {
                    f.polygon(std::iter::once([0.5, 0.5]).chain((0..=32).map(|j| {
                        let angle =
                            sign * TAU * (i as f32 + t * j as f32 / 32.) / n as f32 - FRAC_PI_2;
                        [0.5 + angle.cos(), 0.5 + angle.sin()]
                    })));
                }
            }
            BlindsX | BlindsY | CombX | CombY | BarsX | BarsY | Cascade | Rain | Rising => {
                let n = 16;
                for i in 0..n {
                    let (u, v) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
                    let mid = (u + v) / 2.;
                    match self {
                        BlindsX => f.rect(u, 0., v - t * (v - u), 1.),
                        BlindsY => f.rect(0., u, 1., v - t * (v - u)),
                        BarsX => f.rect(mid - a * (v - u) / 2., 0., mid + a * (v - u) / 2., 1.),
                        BarsY => f.rect(0., mid - a * (v - u) / 2., 1., mid + a * (v - u) / 2.),
                        CombX => {
                            if i % 2 == 0 {
                                f.rect(t, u, 1., v)
                            } else {
                                f.rect(0., u, a, v)
                            }
                        }
                        CombY => {
                            if i % 2 == 0 {
                                f.rect(u, t, v, 1.)
                            } else {
                                f.rect(u, 0., v, a)
                            }
                        }
                        _ => {
                            let offset = if self == Cascade {
                                u
                            } else {
                                ((i * 37) % 17) as f32 / 17.
                            };
                            let cut = (t * 2. - offset).clamp(0., 1.);
                            if self == Rising {
                                f.rect(u, 0., v, 1. - cut)
                            } else {
                                f.rect(u, cut, v, 1.)
                            }
                        }
                    }
                }
            }
            Tiles | Checker | Mosaic | Scatter | Ripple | Wave => {
                let (cols, rows) = if self == Scatter { (28, 18) } else { (12, 8) };
                for y in 0..rows {
                    for x in 0..cols {
                        let (cx, cy) = (
                            (x as f32 + 0.5) / cols as f32,
                            (y as f32 + 0.5) / rows as f32,
                        );
                        let seed = ((x * 671 + y * 131 + x * y * 23) % 997) as f32 / 997.;
                        let delay = match self {
                            Checker => ((x + y) % 2) as f32,
                            Mosaic | Scatter => seed,
                            Ripple => (cx - 0.5).hypot(cy - 0.5) * std::f32::consts::SQRT_2,
                            Wave => (cx + cy) / 2.,
                            _ => 0.,
                        };
                        let ramp = match self {
                            Tiles => 0.,
                            Scatter => 6.,
                            _ => 1.,
                        };
                        let k = 0.5 * (1. - (t * (1. + ramp) - delay * ramp).clamp(0., 1.));
                        let (dx, dy) = (k / cols as f32, k / rows as f32);
                        f.rect(cx - dx, cy - dy, cx + dx, cy + dy);
                    }
                }
            }
            Zigzag | Saw => {
                let curve = (0..=32).map(|j| {
                    let y = j as f32 / 32.;
                    let offset = if self == Zigzag {
                        (j % 2) as f32
                    } else {
                        (j % 4) as f32 / 3.
                    };
                    [
                        t + 0.12 * (offset - 0.5) * (t * std::f32::consts::PI).sin(),
                        y,
                    ]
                });
                f.polygon(curve.chain([[1., 1.], [1., 0.]]));
            }
        }
        if f.counts.is_empty()
            && f.alpha == 1.
            && !matches!(self, FadeSlow | Crossfade | FadeQuick | Random)
        {
            f.alpha = 0.;
        }
        f
    }
}

pub struct Frame {
    pub alpha: f32,
    pub points: Vec<[f32; 2]>,
    pub counts: Vec<i32>,
}

impl Frame {
    pub fn clip(&self, image: &slint::Image) -> slint::Image {
        if self.counts.is_empty() {
            return image.clone();
        }
        let Some(mut pixels) = image.to_rgba8_premultiplied() else {
            return image.clone();
        };
        let (w, h) = (pixels.width(), pixels.height());
        if let Some(mask) = self.mask(w, h)
            && let Some(mut map) = tiny_skia::PixmapMut::from_bytes(pixels.make_mut_bytes(), w, h)
        {
            map.apply_mask(&mask);
        }
        slint::Image::from_rgba8_premultiplied(pixels)
    }
    fn fade(alpha: f32) -> Self {
        Self {
            alpha,
            points: Vec::new(),
            counts: Vec::new(),
        }
    }
    fn full(&mut self) {
        self.rect(0., 0., 1., 1.);
    }
    fn rect(&mut self, x: f32, y: f32, r: f32, b: f32) {
        if r > x && b > y {
            self.polygon([[x, y], [r, y], [r, b], [x, b]]);
        }
    }
    fn polygon(&mut self, points: impl IntoIterator<Item = [f32; 2]>) {
        let start = self.points.len();
        self.points.extend(points);
        self.counts.push((self.points.len() - start) as i32);
    }
    pub fn mask(&self, w: u32, h: u32) -> Option<Mask> {
        let mut path = PathBuilder::new();
        let mut points = self.points.iter();
        for count in &self.counts {
            for (i, [x, y]) in points.by_ref().take(*count as usize).enumerate() {
                let (x, y) = (x * w as f32, y * h as f32);
                if i == 0 {
                    path.move_to(x, y)
                } else {
                    path.line_to(x, y)
                }
            }
            path.close();
        }
        let mut mask = Mask::new(w, h)?;
        mask.fill_path(
            &path.finish()?,
            FillRule::EvenOdd,
            true,
            Transform::identity(),
        );
        Some(mask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_transition_reveals_the_new_photo() {
        for style in Transition::ALL {
            if matches!(style, Transition::Instant | Transition::Random) {
                continue;
            }
            for aspect in [0.5625, 1.778] {
                let mut last = 1.;
                for step in 0..=20 {
                    let f = style.frame(step as f32 / 20., aspect);
                    assert_eq!(f.counts.iter().sum::<i32>() as usize, f.points.len());
                    let area = f.mask(128, 80).map_or(1., |m| {
                        m.data().iter().map(|v| *v as f32).sum::<f32>() / (128. * 80. * 255.)
                    }) * f.alpha;
                    assert!(area <= last + 0.01, "{style:?} reversed at {step}");
                    if step == 0 {
                        assert_eq!(area, 1.)
                    }
                    if step == 10 {
                        assert!(area > 0.01 && area < 0.99, "{style:?}")
                    }
                    last = area;
                }
                assert_eq!(last, 0.);
            }
        }
    }
}
