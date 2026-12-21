use super::{App, Display, Duration, Fit, HashMap, Instant, Timer, TimerMode, with_app};
use crate::{
    cards, collage, platform,
    video::{self, Stream, Tick},
};
use slint::{Image, Model};
use std::{path::Path, rc::Rc};

#[derive(Default)]
pub(super) struct Movies {
    active: HashMap<String, Movie>,
    timer: Timer,
    #[cfg(windows)]
    icons: Timer,
}

pub(super) struct Movie {
    stream: Stream,
    #[cfg(feature = "ui-test")]
    looped: bool,
    cover: Option<Rc<platform::Cover>>,
    fit: Fit,
    preview: Option<Image>,
    preview_at: Instant,
}

impl Movie {
    pub(super) fn open(
        screen: &Display,
        path: &Path,
        fit: Fit,
        live: bool,
        below: Option<&platform::Cover>,
    ) -> Result<Self, String> {
        let stream = Stream::open(path)?;
        let p = &stream.current.pixels;
        if !screen.accepts(p.w, p.h) {
            return Err(format!(
                "Choose a {} video for this display.",
                screen.orientation().to_lowercase()
            ));
        }
        let cover = if live {
            Some(Rc::new(
                platform::Cover::video(screen, p, fit, below)
                    .ok_or("Could not create a video layer on this desktop.")?,
            ))
        } else {
            None
        };
        Ok(Self {
            stream,
            #[cfg(feature = "ui-test")]
            looped: false,
            cover,
            fit,
            preview: None,
            preview_at: Instant::now(),
        })
    }
    fn paint(&self) -> bool {
        self.cover
            .as_ref()
            .is_none_or(|cover| cover.show_video(&self.stream.current.pixels, self.fit))
    }
    fn thumbnail(&self) -> Option<Image> {
        let p = &self.stream.current.pixels;
        let (w, h) = video::scaled_size(p.w, p.h, 400);
        let src = tiny_skia::PixmapRef::from_bytes(&p.rgba, p.w, p.h)?;
        Some(cards::image(&collage::cover(src, w, h)?))
    }
}

impl Movies {
    #[cfg(feature = "ui-test")]
    pub(super) fn time(&self, key: &str) -> Option<f64> {
        Some(self.active.get(key)?.stream.current.at)
    }
    #[cfg(feature = "ui-test")]
    pub(super) fn looped(&self, key: &str) -> bool {
        self.active
            .get(key)
            .is_some_and(|m| m.looped && m.preview.is_some())
    }
    pub(super) fn contains(&self, key: &str) -> bool {
        self.active.contains_key(key)
    }
    pub(super) fn cover(&self, key: &str) -> Option<Rc<platform::Cover>> {
        self.active.get(key)?.cover.clone()
    }
    pub(super) fn preview(&self, key: &str) -> Option<Image> {
        self.active.get(key)?.preview.clone()
    }
    pub(super) fn replace(&mut self, key: &str, movie: Option<Movie>) {
        self.active.remove(key);
        if let Some(m) = movie {
            self.active.insert(key.to_owned(), m);
        }
    }
}

impl App {
    pub(super) fn sync_movies(&mut self) {
        let mut running = false;
        for (key, movie) in &mut self.movies.active {
            let p = &self.config.displays[key];
            // Let the transition reveal the first frame before starting
            // the clock. A short clip must not finish underneath a long wipe.
            let playing = !(p.paused
                || self.effects.revealing(key)
                || self.editor.pending.is_some()
                || (self.selected == *key && self.collages.editing()));
            movie.stream.play(playing);
            let fit = self.fits.get(key).copied().unwrap_or_default();
            if movie.fit != fit {
                movie.fit = fit;
                movie.paint();
            }
            running |= playing;
        }
        #[cfg(windows)]
        if self.path.is_some() {
            let timer = &self.movies.icons;
            if self.movies.active.is_empty() {
                timer.stop();
            } else if !timer.running() {
                timer.start(TimerMode::Repeated, Duration::from_secs(2), || {
                    with_app(|app| {
                        for movie in app.movies.active.values() {
                            if let Some(cover) = &movie.cover {
                                cover.refresh_icons();
                            }
                        }
                    })
                });
            }
        }
        let timer = &self.movies.timer;
        if running && !timer.running() {
            timer.start(TimerMode::Repeated, Duration::from_millis(32), || {
                with_app(App::movie_tick)
            });
        } else if !running {
            timer.stop();
        }
    }

    fn movie_tick(&mut self) {
        let now = Instant::now();
        let tiles = self.ui.as_ref().map(|ui| ui.get_monitors());
        let mut finished = vec![];
        let mut changed = false;
        for (key, movie) in &mut self.movies.active {
            if !movie.stream.playing() {
                continue;
            }
            let status = match movie.stream.tick(now) {
                Ok(Tick::Wait) => continue,
                Ok(Tick::Finished) => {
                    #[cfg(feature = "ui-test")]
                    {
                        movie.looped = true;
                    }
                    if self.config.displays[key].slides && self.players[key].items.len() > 1 {
                        finished.push(key.clone());
                    }
                    continue;
                }
                Ok(Tick::Present) if movie.paint() => Ok(()),
                Ok(Tick::Present) => {
                    Err("Lost the desktop video layer. Select the video to retry.".into())
                }
                Err(e) => Err(e),
            };
            if let Err(e) = status {
                self.notice = e;
                self.config.displays.get_mut(key).unwrap().paused = true;
                changed = true;
                continue;
            }
            // Throttle only the small Slint preview. Desktop playback continues
            // independently when the window is closed to the tray.
            if let Some(tiles) = &tiles
                && now >= movie.preview_at
                && let Some(image) = movie.thumbnail()
            {
                movie.preview_at = now + Duration::from_millis(80);
                movie.preview = Some(image.clone());
                for (i, s) in self.screens.iter().enumerate() {
                    if s.caps.mirror.as_ref().unwrap_or(&s.key) == key
                        && let Some(mut tile) = tiles.row_data(i)
                    {
                        tile.photo = image.clone();
                        tiles.set_row_data(i, tile);
                    }
                }
            }
        }
        for key in finished {
            self.step(&key, true);
            changed = true;
        }
        if changed {
            self.update();
        }
    }
}
