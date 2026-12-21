//! Muted video frames use the source's presentation timestamps.
use crate::platform;
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

pub fn is_video(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "mp4" | "m4v" | "mov" | "wmv" | "avi" | "mkv" | "webm"
    )
}

pub struct Frame {
    pub pixels: platform::Pixels,
    pub at: f64,
    pub duration: f64,
}

pub fn scaled_size(w: u32, h: u32, limit: u32) -> (u32, u32) {
    let scale = (limit as f64 / w.max(h) as f64).min(1.);
    let even = |size: u32| ((size as f64 * scale).round() as u32 & !1).max(2);
    (even(w), even(h))
}

pub fn poster(path: &Path, limit: u32) -> Option<platform::Pixels> {
    Some(platform::Decoder::open(path, limit)?.next().ok()??.pixels)
}

type Sample = Result<Option<Frame>, String>;

pub enum Tick {
    Wait,
    Present,
    Finished,
}

pub struct Stream {
    frames: Receiver<Sample>,
    pub current: Frame,
    pending: Option<Sample>,
    since: Option<Instant>,
    elapsed: f64,
}

fn decode(path: &Path, send: &mpsc::SyncSender<Sample>) -> Result<(), String> {
    // Prebuffer the start of the next loop. Dropping the receiver stops
    // the worker even if it's waiting for space while playback is paused.
    loop {
        let mut decoder = platform::Decoder::open(path, 1920)
            .ok_or("Cannot play this video. Check its codec or try an H.264 MP4.")?;
        let mut any = false;
        while let Some(frame) = decoder.next()? {
            if send.send(Ok(Some(frame))).is_err() {
                return Ok(());
            }
            any = true;
        }
        if !any {
            return Err("Video has no playable frames.".into());
        }
        if send.send(Ok(None)).is_err() {
            return Ok(());
        }
    }
}

impl Stream {
    pub fn open(path: &Path) -> Result<Self, String> {
        let (tx, frames) = mpsc::sync_channel(2);
        let file = path.to_owned();
        std::thread::Builder::new()
            .name("video".into())
            .spawn(move || {
                if let Err(e) = decode(&file, &tx) {
                    let _ = tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        let current = frames
            .recv_timeout(Duration::from_secs(4))
            .map_err(|_| "Video did not start in time.")??
            .ok_or("Empty video.")?;
        Ok(Self {
            frames,
            current,
            pending: None,
            since: None,
            elapsed: 0.,
        })
    }
    pub fn play(&mut self, playing: bool) {
        if playing {
            self.since.get_or_insert_with(Instant::now);
        } else {
            self.since = None;
        }
    }
    pub fn playing(&self) -> bool {
        self.since.is_some()
    }

    pub fn tick(&mut self, now: Instant) -> Result<Tick, String> {
        let Some(last) = self.since else {
            return Ok(Tick::Wait);
        };
        self.elapsed += now.saturating_duration_since(last).as_secs_f64();
        self.since = Some(now);
        let mut result = Tick::Wait;
        // Drop late frames when the UI thread was busy, but bound work per tick.
        for _ in 0..4 {
            if self.pending.is_none() {
                self.pending = Some(match self.frames.try_recv() {
                    Ok(s) => s,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return Err("Video reader stopped.".into()),
                });
            }
            let due = match &self.pending {
                Some(Ok(Some(frame))) => frame.at,
                Some(Ok(None)) => self.current.at + self.current.duration,
                _ => 0.,
            };
            if due > self.elapsed {
                break;
            }
            match self.pending.take().unwrap()? {
                Some(frame) => {
                    self.current = frame;
                    result = Tick::Present;
                }
                None => {
                    self.elapsed = 0.;
                    return Ok(Tick::Finished);
                }
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_clock_pauses_and_waits_for_last_frame_duration() {
        let (tx, frames) = mpsc::sync_channel(3);
        let frame = |at| Frame {
            at,
            duration: 0.25,
            pixels: platform::Pixels {
                w: 1,
                h: 1,
                rgba: vec![0; 4],
            },
        };
        tx.send(Ok(Some(frame(0.25)))).unwrap();
        tx.send(Ok(None)).unwrap();
        tx.send(Ok(Some(frame(0.)))).unwrap();
        let now = Instant::now();
        let mut stream = Stream {
            frames,
            current: frame(0.),
            pending: None,
            since: Some(now),
            elapsed: 0.,
        };
        assert!(matches!(
            stream.tick(now + Duration::from_millis(250)),
            Ok(Tick::Present)
        ));
        stream.play(false);
        assert!(matches!(
            stream.tick(now + Duration::from_secs(5)),
            Ok(Tick::Wait)
        ));
        stream.since = Some(now + Duration::from_secs(5));
        assert!(matches!(
            stream.tick(now + Duration::from_millis(5240)),
            Ok(Tick::Wait)
        ));
        assert!(matches!(
            stream.tick(now + Duration::from_millis(5260)),
            Ok(Tick::Finished)
        ));
        assert!(matches!(
            stream.tick(now + Duration::from_millis(5270)),
            Ok(Tick::Present)
        ));
        assert_eq!(stream.current.at, 0.);
    }

    #[test]
    fn file_types_and_decoder_limits() {
        assert!(is_video(Path::new("holiday.MP4")));
        assert!(!is_video(Path::new("holiday.mp4.jpg")));
        assert_eq!(scaled_size(3840, 2160, 1920), (1920, 1080));
        assert_eq!(scaled_size(2160, 3840, 800), (450, 800));
    }
    #[test]
    #[ignore = "requires WALLRELAY_VIDEO_FIXTURE pointing at a generated 320x180 clip with a red top and blue bottom"]
    fn decode_fixture() {
        let path = std::path::PathBuf::from(std::env::var_os("WALLRELAY_VIDEO_FIXTURE").unwrap());
        assert_eq!(platform::dimensions(&path), Some((320, 180)));
        let mut d = platform::Decoder::open(&path, 160).expect("video reader");
        let mut count = 0;
        let mut previous = -1.;
        while let Some(frame) = d.next().unwrap() {
            let p = frame.pixels;
            assert_eq!((p.w, p.h), (160, 90));
            assert!(p.rgba[0] > 190 && p.rgba[2] < 60, "Expected red top");
            assert!(p.rgba[p.rgba.len() - 2] > 190, "Expected blue bottom");
            assert!(frame.at >= previous && frame.duration > 0.);
            previous = frame.at;
            count += 1;
        }
        assert!(count > 5 && previous > 0.5);
        println!("{count} frames, last timestamp {previous}");
    }
}
