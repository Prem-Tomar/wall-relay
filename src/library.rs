use crate::platform;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use walkdir::WalkDir;

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Display {
    pub key: String,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub width: u32,
    pub height: u32,
    pub builtin: bool,
    pub desktop: PathBuf,
    #[serde(default)]
    pub caps: crate::layout::Capabilities,
}
impl Display {
    pub fn accepts(&self, w: u32, h: u32) -> bool {
        w.cmp(&h) == self.width.cmp(&self.height)
    }
    pub fn orientation(&self) -> &'static str {
        use std::cmp::Ordering::*;
        match self.width.cmp(&self.height) {
            Greater => "Landscape",
            Less => "Portrait",
            Equal => "Square",
        }
    }
}

pub use crate::transitions::Transition;

// Keep the order shared with the wallpaper controls and AppKit bridge.
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
#[repr(i32)]
pub enum Fit {
    #[default]
    Fill,
    Contain,
    Stretch,
    Center,
    #[cfg(windows)]
    Tile,
    #[cfg(windows)]
    Span,
}

impl Fit {
    pub const ALL: &'static [Self] = &[
        Self::Fill,
        Self::Contain,
        Self::Stretch,
        Self::Center,
        #[cfg(windows)]
        Self::Tile,
        #[cfg(windows)]
        Self::Span,
    ];
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub folders: Vec<PathBuf>,
    pub single: Option<PathBuf>,
    pub current: Option<PathBuf>,
    pub slides: bool,
    pub shuffle: bool,
    pub paused: bool,
    pub minutes: u32,
    pub transition: Transition,
    pub transition_ms: u32,
    pub collage_transition: Transition,
    pub collage_ms: u32,
    pub collage: Option<crate::collage::Collage>,
    pub collage_enabled: bool,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            folders: vec![],
            single: None,
            current: None,
            slides: true,
            shuffle: false,
            paused: false,
            minutes: 30,
            transition: Transition::Crossfade,
            transition_ms: 600,
            collage_transition: Transition::Cards,
            collage_ms: 1500,
            collage: None,
            collage_enabled: false,
        }
    }
}
impl Profile {
    pub fn timing(&self, collage: bool) -> (Transition, u32) {
        if collage {
            (self.collage_transition, self.collage_ms)
        } else {
            (self.transition, self.transition_ms)
        }
    }
    pub fn automatic(&self) -> bool {
        self.collage_enabled && self.collage.as_ref().is_some_and(|c| c.automatic)
    }
    pub fn cycling(&self) -> bool {
        if self.collage_enabled {
            self.automatic() && !self.paused
        } else {
            self.slides && !self.paused
        }
    }
    pub fn period(&self) -> Duration {
        Duration::from_secs(u64::from(self.minutes.clamp(1, 1440)) * 60)
    }
    pub fn next(&self, items: &[Photo], forward: bool) -> Option<PathBuf> {
        let total = items.len();
        if total == 0 {
            return None;
        }
        let index = items
            .iter()
            .position(|p| Some(&p.path) == self.current.as_ref());
        let step = if !forward {
            total - 1
        } else if self.shuffle && total > 1 {
            1 + platform::random(total - 1)
        } else {
            1
        };
        Some(items[index.map_or(0, |i| (i + step) % total)].path.clone())
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub shortcuts: BTreeMap<u16, crate::app::shortcuts::Action>,
    pub setups: BTreeMap<String, crate::layout::Setup>,
    pub reconnect: Vec<String>,
    pub displays: BTreeMap<String, Profile>,
    pub quit_on_close: bool,
    pub minimize_to_tray: bool,
    pub hide_taskbar: bool,
    pub show_on_login: bool,
    pub software: bool,
}
impl Config {
    pub fn read(path: &Path) -> Result<Self, String> {
        match fs::read(path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|e| format!("Unable to read settings: {e}"))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let tmp = path.with_extension("tmp");
        let data = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        if fs::read(path).is_ok_and(|saved| saved == data) {
            return Ok(());
        }
        fs::write(&tmp, data)
            .and_then(|_| fs::rename(&tmp, path))
            .map_err(|e| format!("Could not save settings: {e}"))
    }
}
#[derive(Clone, Debug)]
pub struct Photo {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
}
impl Photo {
    pub fn read(path: &Path) -> Option<Self> {
        let (width, height) = platform::dimensions(path)?;
        Some(Self {
            path: path.into(),
            width,
            height,
        })
    }
}
pub type Library = HashMap<String, Vec<Photo>>;
pub struct Scan {
    pub files: Library,
    pub unreadable: usize,
}

fn visible(entry: &walkdir::DirEntry) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN_OR_SYSTEM: u32 = 0x02 | 0x04;
        if entry
            .metadata()
            .is_ok_and(|m| m.file_attributes() & HIDDEN_OR_SYSTEM != 0)
        {
            return false;
        }
    }
    !entry.file_name().to_string_lossy().starts_with('.')
}

pub fn folder_images(
    folder: &Path,
    cancel: impl Fn() -> bool,
    unreadable: &mut usize,
) -> Option<Vec<Photo>> {
    folder_media(folder, cancel, unreadable, false)
}

fn folder_media(
    folder: &Path,
    cancel: impl Fn() -> bool,
    unreadable: &mut usize,
    include_videos: bool,
) -> Option<Vec<Photo>> {
    let mut images = Vec::new();
    for entry in WalkDir::new(folder).into_iter().filter_entry(visible) {
        if cancel() {
            return None;
        }
        let Ok(entry) = entry else {
            *unreadable += 1;
            continue;
        };
        let path = entry.path();
        if !entry.file_type().is_file() || path.to_str().is_none() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(
            ext.as_str(),
            "jpg" | "jpeg" | "png" | "heic" | "heif" | "tiff" | "tif" | "bmp" | "webp"
        ) && !(include_videos && crate::video::is_video(path))
        {
            continue;
        }
        if let Some(photo) = Photo::read(path) {
            images.push(photo)
        } else {
            *unreadable += 1
        }
    }

    images.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Some(images)
}

pub fn scan(profiles: Vec<(Display, Profile)>, cancel: impl Fn() -> bool) -> Option<Scan> {
    let mut unreadable = 0;
    let mut sources = BTreeMap::<PathBuf, Vec<Photo>>::new();
    let mut files = HashMap::new();
    for (screen, p) in profiles {
        if p.collage_enabled {
            let photos = p
                .current
                .as_deref()
                .and_then(Photo::read)
                .filter(|f| screen.accepts(f.width, f.height))
                .into_iter()
                .collect();
            files.insert(screen.key, photos);
            continue;
        }
        let mut seen = BTreeSet::new();
        let mut items = Vec::new();
        for folder in p.folders {
            if !sources.contains_key(&folder) {
                let images = folder_media(&folder, &cancel, &mut unreadable, true)?;
                sources.insert(folder.clone(), images);
            }
            for image in &sources[&folder] {
                if screen.accepts(image.width, image.height) && seen.insert(image.path.clone()) {
                    items.push(image.clone())
                }
            }
        }
        if !p.slides
            && let Some(path) = p.single
            && !seen.contains(&path)
            && let Some(image) = Photo::read(&path)
            && screen.accepts(image.width, image.height)
        {
            items.push(image)
        }
        items.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        files.insert(screen.key, items);
    }
    Some(Scan { files, unreadable })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shuffle_does_not_repeat_and_order_wraps() {
        let items: Vec<_> = ["a", "b", "c"]
            .into_iter()
            .map(|n| Photo {
                path: n.into(),
                width: 2,
                height: 1,
            })
            .collect();
        let mut profile = Profile {
            current: Some("c".into()),
            shuffle: true,
            ..Default::default()
        };
        for _ in 0..30 {
            assert_ne!(profile.next(&items, true), profile.current)
        }
        profile.shuffle = false;
        assert_eq!(profile.next(&items, true), Some("a".into()));
        profile.current = Some("a".into());
        assert_eq!(profile.next(&items, false), Some("c".into()));
        assert_eq!(profile.next(&[], true), None);
    }
    fn landscape() -> Display {
        Display {
            key: "test".into(),
            name: "".into(),
            width: 1920,
            height: 1200,
            builtin: false,
            x: 0.,
            y: 0.,
            w: 1920.,
            h: 1200.,
            desktop: PathBuf::new(),
            caps: Default::default(),
        }
    }
    #[test]
    fn orientation_is_strict_even_after_rotation() {
        let mut screen = landscape();
        assert!(screen.accepts(7680, 4320));
        assert!(!screen.accepts(512, 512));
        std::mem::swap(&mut screen.width, &mut screen.height);
        assert!(screen.accepts(4320, 7680));
        assert!(!screen.accepts(7680, 4320));
    }

    fn temp_folder() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wallrelay-{}-{}",
            std::process::id(),
            platform::random(1 << 30)
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn profile_settings_round_trip_per_display() {
        let dir = temp_folder();
        let path = dir.join("settings.json");
        let mut config = Config::read(&path).unwrap();
        config.displays.insert(
            "a".into(),
            Profile {
                minutes: 5,
                transition: Transition::WipeRight,
                transition_ms: 1500,
                collage_enabled: true,
                collage: Some(crate::collage::Collage {
                    folder: dir.clone(),
                    cells: vec![crate::collage::Cell {
                        file: dir.join("Fixed.jpg"),
                        x: 0.15,
                        y: 0.2,
                        w: 0.3,
                        h: 0.65,
                    }],
                    ..Default::default()
                }),
                paused: true,
                folders: vec![dir.join("First"), dir.join("Second")],
                ..Default::default()
            },
        );
        config.displays.insert(
            "b".into(),
            Profile {
                slides: false,
                single: Some(dir.join("Fixed.jpg")),
                ..Default::default()
            },
        );
        config.setups.insert(
            "Work".into(),
            crate::layout::Setup {
                layout: crate::layout::current(&[landscape()]),
                wallpapers: BTreeMap::from([("test".into(), config.displays["a"].clone())]),
            },
        );
        config.reconnect.push("Work".into());
        config.save(&path).unwrap();
        let restored = Config::read(&path).unwrap();
        assert_eq!(restored.reconnect, ["Work"]);
        assert_eq!(
            restored.setups["Work"].layout,
            crate::layout::current(&[landscape()])
        );
        assert!(restored.setups["Work"].wallpapers["test"].paused);
        assert!(restored.displays["a"].paused);
        assert_eq!(restored.displays["a"].folders.len(), 2);
        assert_eq!(restored.displays["a"].minutes, 5);
        assert_eq!(restored.displays["a"].transition, Transition::WipeRight);
        assert_eq!(
            restored.setups["Work"].wallpapers["test"].transition_ms,
            1500
        );
        let fixed = &restored.displays["a"];
        assert_eq!(fixed.collage, config.displays["a"].collage);
        assert_eq!(
            fixed.collage,
            restored.setups["Work"].wallpapers["test"].collage
        );
        assert_eq!(fixed.timing(true), (Transition::Cards, 1500));
        assert_eq!(fixed.timing(false), (Transition::WipeRight, 1500));
        assert!(fixed.collage_enabled && !fixed.automatic());
        let legacy: Profile = serde_json::from_str(r#"{"minutes":30}"#).unwrap();
        assert_eq!(legacy.transition, Transition::Crossfade);
        assert_eq!(legacy.transition_ms, 600);
        assert!(!restored.displays["b"].slides);
        assert_eq!(restored.displays["b"].single, Some(dir.join("Fixed.jpg")));
        fs::write(&path, b"{").unwrap();
        assert!(Config::read(&path).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    // A minimal 4 × 2 greyscale TIFF with a configurable EXIF orientation.
    fn tiff(orientation: u32) -> Vec<u8> {
        let mut data = b"II*\0\x08\0\0\0\x0a\0".to_vec();
        for (tag, value) in [
            (256u16, 4),
            (257, 2),
            (258, 8),
            (259, 1),
            (262, 1),
            (273, 134),
            (274, orientation),
            (277, 1),
            (278, 2),
            (279, 8),
        ] {
            data.extend(tag.to_le_bytes());
            data.extend(if tag == 273 { 4u16 } else { 3u16 }.to_le_bytes());
            data.extend(1u32.to_le_bytes());
            data.extend(value.to_le_bytes());
        }
        data.extend([0; 4]);
        data.extend([0, 32, 64, 96, 128, 160, 192, 224]);
        data
    }

    #[test]
    fn native_scan_rotates_and_deduplicates_nested_folders() {
        let dir = temp_folder();
        let nested = dir.join("photos");
        fs::create_dir(&nested).unwrap();
        let wide = nested.join("wide.tiff");
        let tall = nested.join("tall.tiff");
        fs::write(&wide, tiff(1)).unwrap();
        fs::write(&tall, tiff(6)).unwrap();
        fs::write(dir.join("bad.png"), b"invalid").unwrap();
        assert_eq!(platform::dimensions(&tall), Some((2, 4)));
        let bitmap = platform::thumb(&tall).unwrap();
        assert!(bitmap.w < bitmap.h);
        let p = Profile {
            folders: vec![dir.clone(), nested],
            ..Default::default()
        };
        let mut portrait = landscape();
        portrait.key = "vertical".into();
        std::mem::swap(&mut portrait.width, &mut portrait.height);
        let jobs = vec![(landscape(), p.clone()), (portrait, p)];
        assert!(scan(jobs.clone(), || true).is_none());
        let result = scan(jobs, || false).unwrap();
        assert_eq!(result.unreadable, 1);
        assert_eq!(result.files["test"].len(), 1);
        assert_eq!(result.files["test"][0].path, wide);
        assert_eq!(result.files["vertical"].len(), 1);
        assert_eq!(result.files["vertical"][0].path, tall);
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_scan_skips_hidden_files_and_preserves_unicode_paths() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = temp_folder();
        let visible = dir.join("空 और सूरज.tif");
        fs::write(&visible, tiff(1)).unwrap();
        let hidden = dir.join("hidden.tif");
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .attributes(0x02)
            .open(&hidden)
            .unwrap();
        fs::write(&hidden, tiff(1)).unwrap();
        let profile = Profile {
            folders: vec![dir.clone()],
            ..Default::default()
        };
        let result = scan(vec![(landscape(), profile)], || false).unwrap();
        assert_eq!(result.unreadable, 0);
        assert_eq!(result.files["test"].len(), 1);
        assert_eq!(result.files["test"][0].path, visible);
        assert_eq!(platform::thumb(&visible).unwrap().rgba.len(), 4 * 2 * 4);
        fs::remove_dir_all(dir).unwrap();
    }
}
