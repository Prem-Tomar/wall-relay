use super::{
    App, Display, Duration, Fit, HashMap, Instant, Timer, TimerMode, Transition, with_app,
};
use crate::{
    Monitor,
    cards::{self, Deck},
    collage::{self, Collage},
    library::Profile,
    platform,
};
use slint::{ComponentHandle, Image, Model};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

// macOS keeps both files pinned until the new image replaces the old one.
struct Staged {
    image: Rc<platform::Cover>,
    original: PathBuf,
    path: PathBuf,
}

// Explorer paints asynchronously behind the opaque outgoing image.
// A long fade can overlap this work. A wipe reveals a fully transparent
// area immediately, so let Windows paint first. Never block the UI thread.
#[cfg(windows)]
fn paint_lead(style: Transition, duration: Duration) -> Duration {
    let overlap = match style {
        Transition::Crossfade
        | Transition::FadeSlow
        | Transition::FadeQuick
        | Transition::Cards => duration / 2,
        _ => Duration::ZERO,
    };
    Duration::from_millis(1200).saturating_sub(overlap)
}

#[derive(Default)]
pub(super) struct Effects {
    active: HashMap<String, Effect>,
    settling: HashMap<String, (Rc<platform::Cover>, Instant)>,
    timer: Timer,
}

pub(super) struct Effect {
    start: Instant,
    duration: Duration,
    lead: Duration,
    style: Transition,
    cover: Option<Rc<platform::Cover>>,
    staged: Option<Staged>,
    deck: Option<Deck>,
    previous: Image,
    aspect: f32,
    progress: f32,
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Effect {
    pub(super) fn outgoing(&self) -> Option<&platform::Cover> {
        self.cover.as_deref()
    }

    pub(super) fn staged(&self) -> bool {
        self.staged.is_some()
    }

    pub(super) fn prepare(
        screen: &Display,
        path: &Path,
        profile: &Profile,
        live: bool,
        previous: Image,
        outgoing: Option<Rc<platform::Cover>>,
        next: Option<(&Collage, Option<Deck>)>,
    ) -> Option<Self> {
        let (style, duration) = profile.timing(next.is_some() || profile.collage_enabled);
        if style == Transition::Instant
            || screen.desktop.as_os_str().is_empty()
            || screen.desktop == path
            || live && !platform::animations_enabled()
        {
            return None;
        }
        let cover = if live {
            outgoing.or_else(|| platform::Cover::new(screen, path).map(Rc::new))
        } else {
            None
        };
        if cover.is_none() && previous.size().width == 0 {
            return None;
        }
        let style = style.resolve();
        let aspect = screen.width as f32 / screen.height as f32;
        let old = profile.collage.as_ref().filter(|_| profile.collage_enabled);
        let deck = if style == Transition::Cards {
            let (layout, prepared) = next
                .map(|(layout, deck)| (Some(layout), deck))
                .unwrap_or_default();
            prepared.or_else(|| Deck::load(&screen.desktop, path, old, layout, aspect))
        } else {
            None
        };
        let duration = Duration::from_millis(duration.clamp(300, 5000) as u64);
        let (staged, lead) = if let Some(upper) = &cover
            && !crate::video::is_video(path)
        {
            // Present the outgoing image before Playback::apply changes
            // the Windows desktop. Reveal Explorer's actual rendering so
            // there's no second image or wallpaper write after the fade.
            #[cfg(windows)]
            {
                upper.present();
                (None, paint_lead(style, duration))
            }
            #[cfg(target_os = "macos")]
            {
                let staged = Staged {
                    image: Rc::new(upper.stage(screen, path)?),
                    original: screen.desktop.clone(),
                    path: path.to_owned(),
                };
                (Some(staged), Duration::ZERO)
            }
        } else {
            (None, Duration::ZERO)
        };
        Some(Self {
            start: Instant::now(),
            duration,
            lead,
            style,
            aspect,
            deck,
            cover,
            staged,
            previous,
            progress: 0.,
        })
    }
}

impl Effects {
    pub(super) fn revealing(&self, key: &str) -> bool {
        self.active.contains_key(key)
    }

    pub(super) fn destination(&self, key: &str) -> Option<Rc<platform::Cover>> {
        self.active
            .get(key)
            .and_then(|e| e.staged.as_ref())
            .map(|s| s.image.clone())
            .or_else(|| self.settling.get(key).map(|(image, _)| image.clone()))
    }

    pub(super) fn original(&self, key: &str) -> Option<&PathBuf> {
        Some(&self.active.get(key)?.staged.as_ref()?.original)
    }

    pub(super) fn start(&mut self, key: &str, effect: Option<Effect>) {
        let previous = self.active.remove(key);
        self.settling.remove(key);
        if let Some(mut effect) = effect {
            // A rapid second selection supersedes the pending system write.
            if let Some(old) = previous.and_then(|e| e.staged)
                && let Some(new) = &mut effect.staged
            {
                new.original = old.original;
            }
            if let Some(cover) = &effect.cover {
                cover.present();
            }
            effect.start = Instant::now() + effect.lead;
            self.active.insert(key.to_owned(), effect);
            if !self.timer.running() {
                self.timer
                    .start(TimerMode::Repeated, Duration::from_millis(16), || {
                        with_app(|app| {
                            let count = app.effects.active.len();
                            if let Err(error) = app.effects.tick(&app.screens, app.ui.as_ref()) {
                                app.notice = error;
                                app.render();
                            }
                            if app.effects.active.len() != count {
                                app.sync_movies();
                            }
                        });
                    });
            }
        }
    }

    pub(super) fn decorate(&self, key: &str, monitor: &mut Monitor) {
        if let Some(effect) = self.active.get(key) {
            if effect.deck.is_some() {
                monitor.previous = effect.previous.clone();
                monitor.progress = 0.;
                return;
            }
            let frame = effect.style.frame(effect.progress, effect.aspect);
            monitor.previous = frame.clip(&effect.previous);
            monitor.progress = 1. - frame.alpha;
        } else {
            monitor.previous = Image::default();
            monitor.progress = 1.;
        }
    }

    fn finish(&mut self, key: &str) -> Result<(), String> {
        let Some(effect) = self.active.remove(key) else {
            return Ok(());
        };
        if let Some(staged) = effect.staged {
            // macOS defers the native write until its staged image is visible.
            drop(effect.cover);
            staged.image.present();
            platform::apply(key, &staged.path)?;
            staged.image.present();
            self.settling.insert(
                key.to_owned(),
                (staged.image, Instant::now() + Duration::from_millis(450)),
            );
        }
        Ok(())
    }

    pub(super) fn finish_all(&mut self) -> Result<(), String> {
        let mut result = Ok(());
        for key in self.active.keys().cloned().collect::<Vec<_>>() {
            result = result.and(self.finish(&key));
        }
        result
    }

    fn tick(&mut self, screens: &[Display], ui: Option<&crate::WallRelay>) -> Result<(), String> {
        let now = Instant::now();
        self.settling.retain(|_, (_, until)| now < *until);
        let mut finished = vec![];
        let tiles = ui.map(|ui| ui.get_monitors());
        for (key, effect) in &mut self.active {
            if now < effect.start {
                // Explorer can reorder desktop children during its repaint.
                #[cfg(windows)]
                if let Some(cover) = &effect.cover {
                    cover.ready();
                }
                continue;
            }
            let t = now.duration_since(effect.start).as_secs_f32() / effect.duration.as_secs_f32();
            if t >= 1. {
                finished.push(key.clone());
            }
            effect.progress = ease(t);
            let frame = effect.style.frame(effect.progress, effect.aspect);
            let cards = effect.deck.as_ref().map(|d| d.frame(t));
            if let Some(cover) = &effect.cover {
                if let Some(p) = &cards {
                    cover.show_cards(p);
                } else {
                    cover.reveal(&frame);
                }
            }
            if tiles.is_some()
                && let Some(p) = &cards
            {
                effect.previous = cards::image(p);
            }
            if let Some(tiles) = &tiles {
                for (i, screen) in screens.iter().enumerate() {
                    if screen.caps.mirror.as_ref().unwrap_or(&screen.key) != key {
                        continue;
                    }
                    if let Some(mut tile) = tiles.row_data(i) {
                        tile.progress = if cards.is_some() {
                            0.
                        } else {
                            1. - frame.alpha
                        };
                        tile.previous = frame.clip(&effect.previous);
                        if t >= 1. {
                            tile.previous = Image::default();
                        }
                        tiles.set_row_data(i, tile);
                    }
                }
            }
        }
        let mut result = Ok(());
        for key in finished {
            result = result.and(self.finish(&key));
        }
        if self.active.is_empty() && self.settling.is_empty() {
            self.timer.stop();
        }
        result
    }
}

impl App {
    pub(super) fn preview_transition(&self) {
        let Some(ui) = &self.ui else { return };
        let Some(profile) = self.config.displays.get(&self.selected) else {
            return;
        };
        let (style, ms) = profile.timing(profile.collage_enabled);
        let style = style.resolve();
        let duration = ms.clamp(300, 5000) as f32 / 1000.;
        let current = self
            .screens
            .iter()
            .find(|s| s.key == self.selected)
            .map(|s| &s.desktop);
        let mut photos = current
            .into_iter()
            .chain(self.previews.wanted.iter().filter(|p| Some(*p) != current))
            .filter_map(|p| {
                let image = self.previews.get(p).to_rgba8_premultiplied()?;
                collage::cover(
                    tiny_skia::PixmapRef::from_bytes(
                        image.as_bytes(),
                        image.width(),
                        image.height(),
                    )?,
                    640,
                    360,
                )
            });
        let before = photos.next().unwrap_or_else(|| sample(false));
        let upcoming = self.collages.upcoming(&self.selected);
        let after = upcoming
            .and_then(|(_, p)| collage::cover(p.as_ref(), 640, 360))
            .or_else(|| photos.next())
            .unwrap_or_else(|| sample(true));
        let layout = profile.collage.as_ref().filter(|_| profile.collage_enabled);
        let deck = (style == Transition::Cards)
            .then(|| Deck::new(&before, &after, layout, upcoming.map(|(c, _)| c)));
        let previous = cards::image(&before);
        ui.set_sample_before(previous.clone());
        ui.set_sample_after(cards::image(&after));
        ui.set_sample_alpha(1.);
        ui.set_show_sample(true);
        let weak = ui.as_weak();
        let start = Instant::now();
        self.sample
            .start(TimerMode::Repeated, Duration::from_millis(16), move || {
                let Some(ui) = weak.upgrade() else { return };
                let t = ((start.elapsed().as_secs_f32() - 0.18) / duration).clamp(0., 1.);
                if !ui.get_show_sample() || t >= 1. {
                    ui.set_sample_alpha(0.);
                    with_app(|a| a.sample.stop());
                } else if let Some(deck) = &deck {
                    ui.set_sample_before(cards::image(&deck.frame(t)));
                } else {
                    let frame = style.frame(ease(t), 16. / 9.);
                    ui.set_sample_before(frame.clip(&previous));
                    ui.set_sample_alpha(frame.alpha);
                }
            });
    }
    pub(super) fn refresh_fit(&mut self) {
        if self.path.is_none() {
            return;
        }
        self.fits.clear();
        for screen in &self.screens {
            if let Some(fit) = platform::image_fit(&screen.key) {
                self.fits.insert(screen.key.clone(), fit);
            }
        }
    }

    pub(super) fn change_fit(&mut self, key: &str, fit: Fit) -> Result<(), String> {
        if self.path.is_some() {
            self.effects.finish_all()?;
            platform::set_fit(key, fit)?;
        }
        self.effects = Effects::default();
        for screen in &self.screens {
            if cfg!(windows) || screen.key == key {
                self.fits.insert(screen.key.clone(), fit);
            }
        }
        Ok(())
    }
}

fn sample(warm: bool) -> tiny_skia::Pixmap {
    let mut pic = tiny_skia::Pixmap::new(640, 360).unwrap();
    for (i, pixel) in pic.data_mut().chunks_exact_mut(4).enumerate() {
        let x = (i % 640) as f32 / 640.;
        let y = (i / 640) as f32 / 360.;
        let light = ((1. - y) * 115. + x * 55.) as u8;
        pixel.copy_from_slice(&if warm {
            [80 + light, 28 + light / 2, 46 + light / 3, 255]
        } else {
            [12 + light / 3, 36 + light, 82 + light, 255]
        });
    }
    pic
}

#[cfg(all(windows, test))]
#[path = "handoff_test.rs"]
mod handoff_test;

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn long_fade_overlaps_the_native_repaint() {
        let duration = Duration::from_secs(3);
        for style in [
            Transition::Crossfade,
            Transition::FadeSlow,
            Transition::FadeQuick,
            Transition::Cards,
        ] {
            assert_eq!(paint_lead(style, duration), Duration::ZERO);
        }
    }

    #[cfg(windows)]
    #[test]
    fn brief_fades_and_geometric_reveals_allow_time_to_paint() {
        let short = Duration::from_millis(300);
        let wipe = paint_lead(Transition::WipeLeft, short);
        assert!(wipe > short);
        assert_eq!(paint_lead(Transition::Crossfade, short) + short / 2, wipe);
        assert_eq!(
            paint_lead(Transition::WipeLeft, Duration::from_secs(5)),
            wipe
        );
    }

    #[test]
    fn easing_is_bounded_and_monotonic() {
        assert_eq!((ease(-0.1), ease(0.5), ease(1.1)), (0., 0.5, 1.));
        for n in 0..100 {
            assert!(ease(n as f32 / 100.) <= ease((n + 1) as f32 / 100.));
        }
    }
}
