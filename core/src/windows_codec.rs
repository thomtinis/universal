use crate::decode::{Picture, check_size};
use crate::tool::ToolError;
use image::{DynamicImage, RgbaImage};
use std::path::Path;
use std::ptr::null;
use windows::Win32::Foundation::{GENERIC_READ, WINCODEC_ERR_COMPONENTNOTFOUND};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICBitmapFrameDecode,
    IWICImagingFactory, WICColorContextProfile, WICConvertBitmapSource,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{HSTRING, Result};

pub(crate) struct ComSession {
    started: bool,
}

impl ComSession {
    pub(crate) fn start() -> Self {
        let outcome = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self {
            started: outcome.is_ok(),
        }
    }
}

impl Drop for ComSession {
    fn drop(&mut self) {
        if self.started {
            unsafe { CoUninitialize() };
        }
    }
}

pub fn decode_with_windows(path: &Path) -> std::result::Result<Picture, ToolError> {
    let _session = ComSession::start();
    let explain = |error: windows::core::Error| {
        if error.code() == WINCODEC_ERR_COMPONENTNOTFOUND {
            ToolError::MissingCodec
        } else {
            ToolError::WindowsCodec(error.message())
        }
    };
    let factory: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
            .map_err(explain)?;
    let frame = open_frame(&factory, path).map_err(explain)?;
    let (width, height) = frame_size(&frame).map_err(explain)?;
    check_size(width, height)?;
    let bytes = read_pixels(&frame, width, height).map_err(explain)?;
    let pixels = RgbaImage::from_raw(width, height, bytes).ok_or(ToolError::Crashed)?;
    let opaque = pixels.pixels().all(|pixel| pixel.0[3] == u8::MAX);
    let pixels = DynamicImage::from(pixels);
    Ok(Picture {
        pixels: if opaque {
            pixels.into_rgb8().into()
        } else {
            pixels
        },
        icc_profile: read_profile(&factory, &frame).ok().flatten(),
    })
}

fn open_frame(factory: &IWICImagingFactory, path: &Path) -> Result<IWICBitmapFrameDecode> {
    let name = HSTRING::from(path);
    unsafe {
        factory
            .CreateDecoderFromFilename(&name, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?
            .GetFrame(0)
    }
}

fn frame_size(frame: &IWICBitmapFrameDecode) -> Result<(u32, u32)> {
    let (mut width, mut height) = (0, 0);
    unsafe { frame.GetSize(&mut width, &mut height) }?;
    Ok((width, height))
}

fn read_pixels(frame: &IWICBitmapFrameDecode, width: u32, height: u32) -> Result<Vec<u8>> {
    let stride = width * 4;
    let mut bytes = vec![0; stride as usize * height as usize];
    unsafe {
        WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, frame)?.CopyPixels(
            null(),
            stride,
            &mut bytes,
        )
    }?;
    Ok(bytes)
}

fn read_profile(
    factory: &IWICImagingFactory,
    frame: &IWICBitmapFrameDecode,
) -> Result<Option<Vec<u8>>> {
    let context = unsafe { factory.CreateColorContext() }?;
    let mut count = 0;
    unsafe { frame.GetColorContexts(&mut [Some(context.clone())], &mut count) }?;
    if count == 0 || unsafe { context.GetType() }? != WICColorContextProfile {
        return Ok(None);
    }
    let mut length = 0;
    unsafe { context.GetProfileBytes(&mut [], &mut length) }?;
    let mut profile = vec![0; length as usize];
    unsafe { context.GetProfileBytes(&mut profile, &mut length) }?;
    Ok(Some(profile))
}
