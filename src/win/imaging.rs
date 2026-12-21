//! Read metadata without decoding the full image. Scale before rotating previews.
use std::path::Path;
use windows::{
    Win32::{
        Foundation::{E_INVALIDARG, GENERIC_READ},
        Graphics::Imaging::*,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, StructuredStorage::*},
    },
    core::{HSTRING, Result, w},
};

pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

struct Photo {
    factory: IWICImagingFactory,
    frame: IWICBitmapFrameDecode,
    width: u32,
    height: u32,
    orientation: u16,
}

fn orientation(frame: &IWICBitmapFrameDecode) -> Option<u16> {
    unsafe {
        let reader = frame.GetMetadataQueryReader().ok()?;
        for tag in [
            w!("/app1/ifd/{ushort=274}"),
            w!("/ifd/{ushort=274}"),
            w!("/eXIf/{ushort=274}"),
        ] {
            let mut value = PROPVARIANT::default();
            if reader.GetMetadataByName(tag, &mut value).is_ok() {
                let result = PropVariantToUInt16(&value).ok();
                let _ = PropVariantClear(&mut value);
                return result;
            }
        }
    }
    None
}

fn open(path: &Path) -> Result<Photo> {
    super::init_com()?;
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFilename(
            &HSTRING::from(path.as_os_str()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;
        if width == 0 || height == 0 {
            return Err(E_INVALIDARG.into());
        }
        let orientation = orientation(&frame).unwrap_or(1);
        Ok(Photo {
            factory,
            frame,
            width,
            height,
            orientation,
        })
    }
}

pub fn dimensions(path: &Path) -> Option<(u32, u32)> {
    if crate::video::is_video(path) {
        return super::video::dimensions(path);
    }
    let photo = open(path).ok()?;
    Some(if matches!(photo.orientation, 5..=8) {
        (photo.height, photo.width)
    } else {
        (photo.width, photo.height)
    })
}

pub fn thumb(path: &Path) -> Option<Pixels> {
    scaled(path, 800)
}

pub fn scaled(path: &Path, limit: u32) -> Option<Pixels> {
    if crate::video::is_video(path) {
        return crate::video::poster(path, limit);
    }
    preview(open(path).ok()?, limit, &GUID_WICPixelFormat32bppPRGBA).ok()
}

pub(super) fn backdrop(path: &Path, limit: u32) -> Option<Pixels> {
    preview(
        open(path).ok()?,
        limit.min(4096),
        &GUID_WICPixelFormat32bppBGR,
    )
    .ok()
}

fn preview(photo: Photo, limit: u32, format: &windows::core::GUID) -> Result<Pixels> {
    let scale = (f64::from(limit) / f64::from(photo.width.max(photo.height))).min(1.);
    let scaled = |v: u32| (f64::from(v) * scale).round().max(1.) as u32;
    let transform = match photo.orientation {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => WICBitmapTransformOptions(
            WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0,
        ),
        6 => WICBitmapTransformRotate90,
        7 => WICBitmapTransformOptions(
            WICBitmapTransformRotate90.0 | WICBitmapTransformFlipVertical.0,
        ),
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    };
    unsafe {
        let scaler = photo.factory.CreateBitmapScaler()?;
        scaler.Initialize(
            &photo.frame,
            scaled(photo.width),
            scaled(photo.height),
            WICBitmapInterpolationModeFant,
        )?;
        let rotated = photo.factory.CreateBitmapFlipRotator()?;
        rotated.Initialize(&scaler, transform)?;
        let source = WICConvertBitmapSource(format, &rotated)?;
        let (mut w, mut h) = (0, 0);
        source.GetSize(&mut w, &mut h)?;
        let mut rgba = vec![0; (w * h * 4) as usize];
        source.CopyPixels(std::ptr::null(), w * 4, &mut rgba)?;
        Ok(Pixels { w, h, rgba })
    }
}
