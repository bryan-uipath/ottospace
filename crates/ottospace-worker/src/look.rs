//! A picture of one window as it is drawn, whatever covers it: nothing is raised, focused or moved. Another app's
//! window over it is not in it.

use std::ffi::c_void;

use ottospace_agents::apps::Said;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GdiFlush, HALFTONE, HBITMAP, HDC, HGDIOBJ, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsHungAppWindow, PW_RENDERFULLCONTENT};

use crate::{apps, uia};

/// The longest side given: a larger picture is scaled down by the model's API anyway.
const MOST: i32 = 1_568;
/// Room left around a part.
const AROUND: i32 = 12;
/// A window larger than any screen is not drawn.
const LARGEST: i32 = 16_384;

/// Window `id`, or where the first control whose name has `query` in it is. On a thread of its own, as a read.
pub(crate) fn look(id: u64, query: Option<&str>) -> Result<Said, String> {
    let query = query.map(str::to_lowercase);
    let looking = std::thread::spawn(move || {
        // SAFETY: this thread alone, before it asks for any place: pixels, not points scaled for it.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let window = HWND(id as usize as *mut _);
        let mut on = RECT::default();
        // SAFETY: reads of a window by its handle: one gone since fails.
        unsafe { GetWindowRect(window, &mut on) }.map_err(|_| "that window is gone")?;
        // SAFETY: the same.
        if unsafe { IsHungAppWindow(window) }.as_bool() {
            return Err("the app is not answering: try again".into());
        }
        let (wide, high) = (on.right - on.left, on.bottom - on.top);
        if !(1..=LARGEST).contains(&wide) || !(1..=LARGEST).contains(&high) {
            return Err("that window has no size to picture".into());
        }
        let part = match &query {
            None => [0, 0, wide, high],
            Some(query) => {
                let _com = uia::Com::start()?;
                let tree = uia::tree(id).map_err(|e| format!("the window could not be read: {e}"))?;
                let found = apps::find(&tree, query).ok_or("no control's name has the query in it")?;
                let [left, top, right, bottom] = found.at;
                part([left - on.left, top - on.top, right - on.left, bottom - on.top], (wide, high))
                    .ok_or("that control is not in view: nothing to picture")?
            }
        };
        picture(window, (wide, high), part)
    });
    looking.join().map_err(|_| "the window could not be pictured".to_string())?
}

/// `of` with room around it, as much as is in a window of `size`.
fn part(of: [i32; 4], (wide, high): (i32, i32)) -> Option<[i32; 4]> {
    let [left, top, right, bottom] = of;
    if left >= right || top >= bottom || right <= 0 || bottom <= 0 || left >= wide || top >= high {
        return None;
    }
    Some([(left - AROUND).max(0), (top - AROUND).max(0), (right + AROUND).min(wide), (bottom + AROUND).min(high)])
}

/// `size` as it is given: no side over `MOST`, its shape kept.
fn fit((wide, high): (i32, i32)) -> (i32, i32) {
    let long = wide.max(high);
    if long <= MOST {
        return (wide, high);
    }
    let side = |n: i32| ((i64::from(n) * i64::from(MOST) / i64::from(long)) as i32).max(1);
    (side(wide), side(high))
}

fn picture(window: HWND, size: (i32, i32), part: [i32; 4]) -> Result<Said, String> {
    let failed = || "the window could not be pictured".to_string();
    let (whole, [left, top, right, bottom]) = (Canvas::new(size).ok_or_else(failed)?, part);
    // SAFETY: the canvas is of the window's size and lives through the call.
    if !unsafe { PrintWindow(window, whole.dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)) }.as_bool() {
        return Err(failed());
    }
    let from = (right - left, bottom - top);
    let to = fit(from);
    let given = Canvas::new(to).ok_or_else(failed)?;
    // SAFETY: both canvases live through the call, and `part` is within the first.
    let drawn = unsafe {
        SetStretchBltMode(given.dc, HALFTONE);
        StretchBlt(given.dc, 0, 0, to.0, to.1, Some(whole.dc), left, top, from.0, from.1, SRCCOPY)
    };
    if !drawn.as_bool() {
        return Err(failed());
    }
    let rgb = given.rgb();
    // One that keeps itself out of pictures, or has drawn nothing yet, comes as one colour.
    if rgb.as_chunks::<3>().0.iter().all(|pixel| pixel == &rgb[..3]) {
        return Err("the picture is blank: the window keeps itself out of pictures, or has drawn nothing yet".into());
    }
    let png = png(&rgb, to).map_err(|e| format!("the picture: {e}"))?;
    let scaled = if to == from { String::new() } else { format!(", scaled from {} by {}", from.0, from.1) };
    Ok(Said { text: format!("{} by {} pixels{scaled}", to.0, to.1), png: Some(png) })
}

fn png(rgb: &[u8], (wide, high): (i32, i32)) -> Result<Vec<u8>, png::EncodingError> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, wide as u32, high as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgb)?;
    writer.finish()?;
    Ok(out)
}

/// A bitmap in memory, 32 bits a pixel, top row first, to draw on.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    was: HGDIOBJ,
    bits: *const u8,
    len: usize,
}

impl Canvas {
    fn new((wide, high): (i32, i32)) -> Option<Self> {
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: wide,
            biHeight: -high,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
        let mut bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: `info` and `bits` outlive the calls; what is made is freed here or as this drops.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let was = SelectObject(dc, bitmap.into());
            Some(Self { dc, bitmap, was, bits: bits.cast(), len: wide as usize * high as usize * 4 })
        }
    }

    fn rgb(&self) -> Vec<u8> {
        // SAFETY: the bitmap's own pixels, `len` bytes while it lives, with no drawing left under way.
        let bgrx = unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, self.len)
        };
        bgrx.as_chunks::<4>().0.iter().flat_map(|&[b, g, r, _]| [r, g, b]).collect()
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: made in `new`, each freed once, the bitmap out of the context first.
        unsafe {
            SelectObject(self.dc, self.was);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_scaled_to_fit_and_keeps_its_shape() {
        assert_eq!(fit((800, 600)), (800, 600));
        assert_eq!(fit((3136, 1000)), (1568, 500));
        assert_eq!(fit((10, 16_000)), (1, 1568));
    }

    #[test]
    fn a_part_stays_in_its_window() {
        assert_eq!(part([100, 100, 200, 150], (800, 600)), Some([88, 88, 212, 162]));
        assert_eq!(part([-5, 0, 900, 700], (800, 600)), Some([0, 0, 800, 600]));
        for gone in [[0, 0, 0, 0], [900, 10, 950, 20], [-50, 10, -10, 20]] {
            assert_eq!(part(gone, (800, 600)), None);
        }
    }

    #[test]
    fn a_canvas_starts_black_and_is_a_png() {
        let rgb = Canvas::new((3, 2)).unwrap().rgb();
        assert_eq!(rgb, [0; 18]);
        assert!(png(&rgb, (3, 2)).unwrap().starts_with(b"\x89PNG"));
    }
}
