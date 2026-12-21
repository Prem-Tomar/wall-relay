//! Decode file-backed video only. A reader and its samples stay on the
//! thread that opened them. No audio stream is selected.
use super::imaging::Pixels;
use crate::video::{Frame, scaled_size};
use std::path::Path;
use windows::{
    Win32::{
        Foundation::{E_FAIL, E_INVALIDARG},
        Media::MediaFoundation::*,
    },
    core::{HSTRING, Interface, Result},
};

const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

struct Runtime;
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}
// Shut down while the apartment is still alive, outside TLS teardown.
struct Reader(IMFSourceReader, Runtime);
impl std::ops::Deref for Reader {
    type Target = IMFSourceReader;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

fn reader(path: &Path) -> Result<Reader> {
    if !path.is_file() {
        return Err(E_INVALIDARG.into());
    }
    super::init_com()?;
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
    }
    let runtime = Runtime;
    unsafe {
        let mut options = None;
        MFCreateAttributes(&mut options, 2)?;
        let options = options.ok_or(E_FAIL)?;
        options.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        // The source resolver interprets the '?' in canonical Windows paths
        // as a URL query separator.
        let url = match absolute.to_str() {
            Some(s) if s.starts_with(r"\\?\UNC\") => HSTRING::from(format!(r"\\{}", &s[8..])),
            Some(s) if s.starts_with(r"\\?\") && s.as_bytes().get(5) == Some(&b':') => {
                HSTRING::from(&s[4..])
            }
            _ => HSTRING::from(absolute.as_os_str()),
        };
        let reader = MFCreateSourceReaderFromURL(&url, &options)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(STREAM, true)?;
        Ok(Reader(reader, runtime))
    }
}

fn format(reader: &IMFSourceReader) -> Result<(u32, u32, u32)> {
    unsafe {
        let media = reader.GetNativeMediaType(STREAM, 0)?;
        let size = media.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = ((size >> 32) as u32, size as u32);
        if w == 0 || h == 0 || w > 16384 || h > 16384 || u64::from(w) * u64::from(h) > 70_000_000 {
            return Err(E_INVALIDARG.into());
        }
        let rotation = media.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0);
        Ok((w, h, rotation))
    }
}
pub fn dimensions(path: &Path) -> Option<(u32, u32)> {
    let (w, h, angle) = reader(path)
        .and_then(|r| format(&r))
        .map_err(|e| eprintln!("Video metadata: {e}"))
        .ok()?;
    Some(if matches!(angle, 90 | 270) {
        (h, w)
    } else {
        (w, h)
    })
}

pub struct Decoder {
    reader: Reader,
    w: u32,
    h: u32,
    stride: i32,
    rotation: u32,
    start: Option<i64>,
}
impl Decoder {
    pub fn open(path: &Path, limit: u32) -> Option<Self> {
        Self::create(path, limit)
            .map_err(|e| eprintln!("Video open: {e}"))
            .ok()
    }
    fn create(path: &Path, limit: u32) -> Result<Self> {
        let reader = reader(path)?;
        let (w, h, rotation) = format(&reader)?;
        let (ow, oh) = scaled_size(w, h, limit);
        unsafe {
            let media = MFCreateMediaType()?;
            media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            media.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            media.SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(ow) << 32) | u64::from(oh))?;
            media.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            reader.SetCurrentMediaType(STREAM, None, &media)?;
            let actual = reader.GetCurrentMediaType(STREAM)?;
            if actual.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_RGB32
                || actual.GetUINT64(&MF_MT_FRAME_SIZE)? != media.GetUINT64(&MF_MT_FRAME_SIZE)?
            {
                return Err(E_INVALIDARG.into());
            }
            let stride = actual
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map(|v| v as i32)
                .unwrap_or(-(ow as i32) * 4);
            Ok(Self {
                reader,
                w: ow,
                h: oh,
                stride,
                rotation,
                start: None,
            })
        }
    }

    pub fn next(&mut self) -> std::result::Result<Option<Frame>, String> {
        self.read()
            .map_err(|e| format!("Video decoding failed: {e}"))
    }
    fn read(&mut self) -> Result<Option<Frame>> {
        unsafe {
            loop {
                let (mut flags, mut timestamp, mut sample) = (0, 0, None);
                self.reader.ReadSample(
                    STREAM,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut timestamp),
                    Some(&mut sample),
                )?;
                if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                    return Err(E_FAIL.into());
                }
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    let actual = self.reader.GetCurrentMediaType(STREAM)?;
                    let size = actual.GetUINT64(&MF_MT_FRAME_SIZE)?;
                    if actual.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_RGB32
                        || size != (u64::from(self.w) << 32) | u64::from(self.h)
                    {
                        return Err(E_INVALIDARG.into());
                    }
                    self.stride = actual
                        .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                        .map(|v| v as i32)
                        .unwrap_or(self.stride);
                }
                let Some(sample) = sample else {
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        return Ok(None);
                    }
                    continue;
                };
                let duration = sample.GetSampleDuration().unwrap_or(333_333);
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut ptr, mut len) = (std::ptr::null_mut(), 0);
                let pixels = if let Ok(surface) = buffer.cast::<IMF2DBuffer2>() {
                    let (mut top, mut pitch) = (std::ptr::null_mut(), 0);
                    surface.Lock2DSize(
                        MF2DBuffer_LockFlags_Read,
                        &mut top,
                        &mut pitch,
                        &mut ptr,
                        &mut len,
                    )?;
                    let first = (top as usize).checked_sub(ptr as usize);
                    let pixels = if ptr.is_null() {
                        None
                    } else {
                        first.and_then(|offset| {
                            self.convert(
                                std::slice::from_raw_parts(ptr, len as usize),
                                offset,
                                pitch,
                            )
                        })
                    };
                    surface.Unlock2D()?;
                    pixels
                } else {
                    buffer.Lock(&mut ptr, None, Some(&mut len))?;
                    let first = if self.stride < 0 {
                        (self.h - 1) as usize * self.stride.unsigned_abs() as usize
                    } else {
                        0
                    };
                    let pixels = if ptr.is_null() {
                        None
                    } else {
                        self.convert(
                            std::slice::from_raw_parts(ptr, len as usize),
                            first,
                            self.stride,
                        )
                    };
                    buffer.Unlock()?;
                    pixels
                };
                let elapsed = timestamp.saturating_sub(*self.start.get_or_insert(timestamp));
                return Ok(Some(Frame {
                    pixels: pixels.ok_or(E_FAIL)?,
                    at: elapsed.max(0) as f64 / 1e7,
                    duration: duration.max(1) as f64 / 1e7,
                }));
            }
        }
    }

    fn convert(&self, bytes: &[u8], first: usize, pitch: i32) -> Option<Pixels> {
        let (w, h) = (self.w as usize, self.h as usize);
        if (pitch.unsigned_abs() as usize) < w * 4 {
            return None;
        }
        let mut rgba = vec![0; w * h * 4];
        for y in 0..h {
            let start = first.checked_add_signed(y as isize * pitch as isize)?;
            let line = bytes.get(start..start + w * 4)?;
            for (x, p) in line.chunks_exact(4).enumerate() {
                let idx = match self.rotation {
                    90 => x * h + (h - 1 - y),
                    180 => (h - 1 - y) * w + (w - 1 - x),
                    270 => (w - 1 - x) * h + y,
                    _ => y * w + x,
                };
                rgba[idx * 4..idx * 4 + 4].copy_from_slice(&[p[2], p[1], p[0], 255]);
            }
        }
        let (w, h) = if matches!(self.rotation, 90 | 270) {
            (self.h, self.w)
        } else {
            (self.w, self.h)
        };
        Some(Pixels { w, h, rgba })
    }
}
