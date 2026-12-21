use crate::library::{Display, Photo, Profile};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    time::Instant,
};

#[derive(Default)]
pub struct Playback {
    pub items: Vec<Photo>,
    pub due: Option<Instant>,
    history: VecDeque<PathBuf>,
}

impl Playback {
    pub fn active(&self, p: &Profile) -> bool {
        p.automatic()
            || (!p.collage_enabled
                && ((p.slides && self.items.len() > 1)
                    || p.current.as_deref().is_some_and(crate::video::is_video)))
    }

    pub fn schedule(&mut self, p: &Profile, now: Instant) {
        if self.active(p)
            && p.cycling()
            && !p.current.as_deref().is_some_and(crate::video::is_video)
        {
            self.due.get_or_insert(now + p.period());
        } else {
            self.due = None;
        }
    }

    pub fn current(&self, p: &Profile) -> Option<usize> {
        self.items
            .iter()
            .position(|f| Some(&f.path) == p.current.as_ref())
    }

    pub fn refresh(&mut self, items: Vec<Photo>, p: &Profile, restore: bool) -> Option<PathBuf> {
        self.items = items;
        self.history
            .retain(|path| self.items.iter().any(|i| &i.path == path));
        if p.collage_enabled {
            return self
                .current(p)
                .filter(|_| restore)
                .map(|i| self.items[i].path.clone());
        }
        if !p.slides
            && let Some(single) = &p.single
        {
            // Never replace a missing or rotated fixed photo with a different one.
            return ((restore || Some(single) != p.current.as_ref())
                && self.items.iter().any(|f| &f.path == single))
            .then(|| single.clone());
        }
        match self.current(p) {
            Some(_) if !restore => None,
            Some(index) => Some(self.items[index].path.clone()),
            None => self.items.first().map(|f| f.path.clone()),
        }
    }

    pub fn step(&mut self, p: &Profile, forward: bool) -> Option<PathBuf> {
        self.due = None;
        if !forward && let Some(path) = self.history.pop_back() {
            return Some(path);
        }
        p.next(&self.items, forward)
    }

    pub fn apply(
        &mut self,
        screen: &Display,
        p: &mut Profile,
        path: &Path,
        forward: bool,
        preview: bool,
    ) -> Result<(), String> {
        // A file can be replaced between indexing and a timer firing.
        let photo = Photo::read(path).ok_or("Cannot open this photo or video.")?;
        if !screen.accepts(photo.width, photo.height) {
            return Err(format!(
                "Choose a {} photo or video for this display.",
                screen.orientation().to_lowercase()
            ));
        }
        if !preview && !crate::video::is_video(path) {
            crate::platform::apply(&screen.key, path)?;
        }
        if forward
            && let Some(old) = &p.current
            && path != old
        {
            if self.history.len() == 32 {
                self.history.pop_front();
            }
            self.history.push_back(old.clone());
        }
        p.current = Some(path.to_owned());
        self.due = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photos() -> Vec<Photo> {
        ["a.png", "b.png"]
            .into_iter()
            .map(|path| Photo {
                path: path.into(),
                width: 7680,
                height: 4320,
            })
            .collect()
    }

    #[test]
    fn refresh_preserves_deadline_and_does_not_reapply_current_image() {
        let mut state = Playback::default();
        let mut profile = Profile {
            current: Some("b.png".into()),
            ..Default::default()
        };
        assert_eq!(state.refresh(photos(), &profile, true), profile.current);
        let now = Instant::now();
        state.schedule(&profile, now);
        assert_eq!(state.refresh(photos(), &profile, false), None);
        state.schedule(&profile, now + profile.period());
        assert_eq!(state.due, Some(now + profile.period()));
        profile.paused = true;
        state.schedule(&profile, now);
        assert_eq!(state.due, None);
    }

    #[test]
    fn videos_wait_for_end_of_stream_and_photos_restore_the_timer() {
        let mut state = Playback::default();
        let mut items = photos();
        items[1].path = "b.mp4".into();
        let mut profile = Profile {
            current: Some("a.png".into()),
            ..Default::default()
        };
        let now = Instant::now();
        state.refresh(items, &profile, false);
        state.schedule(&profile, now);
        assert!(state.due.is_some());
        profile.current = state.step(&profile, true);
        assert_eq!(profile.current, Some("b.mp4".into()));
        state.schedule(&profile, now);
        assert!(state.due.is_none());
        profile.slides = false;
        assert!(state.active(&profile));
        state.schedule(&profile, now);
        assert!(state.due.is_none());
        profile.slides = true;
        profile.current = state.step(&profile, true);
        assert_eq!(profile.current, Some("a.png".into()));
        state.schedule(&profile, now);
        assert_eq!(state.due, Some(now + profile.period()));
    }

    #[test]
    fn fixed_image_is_not_substituted_when_missing() {
        let mut state = Playback::default();
        let profile = Profile {
            slides: false,
            single: Some("missing.png".into()),
            ..Default::default()
        };
        assert_eq!(state.refresh(photos(), &profile, true), None);
        state.schedule(&profile, Instant::now());
        assert_eq!(state.due, None);
    }
}
