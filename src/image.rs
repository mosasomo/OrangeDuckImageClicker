//! Reading and writing pictures with Windows' own decoder.
use std::{mem::zeroed, path::Path, ptr::{null, null_mut}};
use windows_sys::{core::GUID, Win32::Graphics::{Gdi::HBITMAP, GdiPlus::*}};

#[derive(Clone)]
pub struct Image { pub w: usize, pub h: usize, /** 0xAARRGGBB */ pub px: Vec<u32> }

const ARGB32: i32 = 0x26200A;

fn wide(p: &Path) -> Vec<u16> { use std::os::windows::ffi::OsStrExt; p.as_os_str().encode_wide().chain([0]).collect() }

fn with_gdiplus<T>(work: impl FnOnce() -> Option<T>) -> Option<T> {
    unsafe {
        let (mut token, mut input): (usize, GdiplusStartupInput) = (0, zeroed());
        input.GdiplusVersion = 1;
        if GdiplusStartup(&mut token, &input, null_mut()) != 0 { return None; }
        let out = work();
        GdiplusShutdown(token);
        out
    }
}

unsafe fn read(bmp: *mut GpBitmap) -> Option<Image> {
    let (mut w, mut h) = (0u32, 0u32);
    GdipGetImageWidth(bmp.cast(), &mut w);
    GdipGetImageHeight(bmp.cast(), &mut h);
    let mut px = vec![0u32; (w * h) as usize];
    let ok = (0..h).all(|y| (0..w).all(|x| GdipBitmapGetPixel(bmp, x as i32, y as i32, &mut px[(y * w + x) as usize]) == 0));
    GdipDisposeImage(bmp.cast());
    (ok && w > 0 && h > 0).then_some(Image { w: w as usize, h: h as usize, px })
}

impl Image {
    pub fn load(path: &Path) -> Option<Image> {
        with_gdiplus(|| unsafe {
            let mut bmp: *mut GpBitmap = null_mut();
            if GdipCreateBitmapFromFile(wide(path).as_ptr(), &mut bmp) == 0 { read(bmp) } else { None }
        })
    }

    #[allow(dead_code)]
    pub fn from_hbitmap(h: HBITMAP) -> Option<Image> {
        with_gdiplus(|| unsafe {
            let mut bmp: *mut GpBitmap = null_mut();
            if GdipCreateBitmapFromHBITMAP(h, null_mut(), &mut bmp) == 0 { read(bmp) } else { None }
        })
    }

    #[allow(dead_code)]
    pub fn save_png(&self, path: &Path) -> bool {
        const PNG: GUID = GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
        let temp = path.with_extension("tmp");
        with_gdiplus(|| unsafe {
            let mut bmp: *mut GpBitmap = null_mut();
            if GdipCreateBitmapFromScan0(self.w as i32, self.h as i32, self.w as i32 * 4, ARGB32, self.px.as_ptr().cast(), &mut bmp) != 0 { return None; }
            let ok = GdipSaveImageToFile(bmp.cast(), wide(&temp).as_ptr(), &PNG, null()) == 0;
            GdipDisposeImage(bmp.cast());
            ok.then_some(())
        }).is_some() && std::fs::rename(&temp, path).is_ok()
    }
}
