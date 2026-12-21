use crate::mac;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use walkdir::WalkDir;

#[derive(Debug, Deserialize, Clone)]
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
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            folders: vec![],
            single: None,
            current: None,
            slides: true,
            shuffle: true,
            paused: false,
            minutes: 30,
        }
    }
}
impl Profile {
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
            1 + mac::random(total - 1)
        } else {
            1
        };
        Some(items[index.map_or(0, |i| (i + step) % total)].path.clone())
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub displays: BTreeMap<String, Profile>,
    pub quit_on_close: bool,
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
        let (width, height) = mac::dimensions(path)?;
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

pub fn scan(profiles: Vec<(Display, Profile)>, cancel: impl Fn() -> bool) -> Option<Scan> {
    let mut unreadable = 0;
    let mut sources = BTreeMap::<PathBuf, Vec<Photo>>::new();
    let mut files = HashMap::new();
    for (screen, p) in profiles {
        let mut seen = BTreeSet::new();
        let mut items = Vec::new();
        for folder in p.folders {
            if !sources.contains_key(&folder) {
                let mut images = Vec::new();
                for entry in WalkDir::new(&folder).into_iter().filter_entry(|e| {
                    e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.')
                }) {
                    if cancel() {
                        return None;
                    }
                    let Ok(entry) = entry else {
                        unreadable += 1;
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
                    ) {
                        continue;
                    }
                    if let Some(photo) = Photo::read(path) {
                        images.push(photo)
                    } else {
                        unreadable += 1
                    }
                }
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
    #[test]
    fn orientation_is_strict_even_after_rotation() {
        let mut screen = Display {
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
        };
        assert!(screen.accepts(7680, 4320));
        assert!(!screen.accepts(512, 512));
        std::mem::swap(&mut screen.width, &mut screen.height);
        assert!(screen.accepts(4320, 7680));
        assert!(!screen.accepts(7680, 4320));
    }
}
