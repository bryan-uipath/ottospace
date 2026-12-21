//! A pane's recording as an H.264 mp4 (`swift/listen/Sources/Record.swift`, AVAssetWriter): RGBA
//! frames (a terminal's rows) or a page's own pixel buffers, each at its own time, the last held
//! until `finish`. Nothing on screen is captured.

use std::ffi::{CString, c_void};
use std::path::Path;
use std::ptr::NonNull;

unsafe extern "C" {
    fn ottospace_rec_open(path: *const std::ffi::c_char, width: isize, height: isize) -> *mut c_void;
    fn ottospace_rec_frame(handle: *mut c_void, rgba: *const u8, stride: isize, ms: i64) -> bool;
    fn ottospace_rec_buffer(handle: *mut c_void, source: *mut c_void, ms: i64) -> bool;
    fn ottospace_rec_close(handle: *mut c_void, ms: i64) -> bool;
}

/// An mp4 being written. Dropped unfinished, it is finished at its last frame.
pub struct Mp4 {
    handle: Option<NonNull<c_void>>,
    size: (usize, usize),
    last: u64,
}

// The writer is used from one thread at a time: whoever holds the `Mp4`.
unsafe impl Send for Mp4 {}

impl Mp4 {
    /// A new file at `path`, `width`×`height` pixels, both even (H.264's).
    pub fn create(path: &Path, (width, height): (usize, usize)) -> Result<Self, String> {
        if width == 0 || height == 0 || width % 2 == 1 || height % 2 == 1 || width.max(height) > 4096 {
            return Err(format!("no video of {width}x{height}"));
        }
        let path = CString::new(path.to_string_lossy().as_bytes()).map_err(|_| "a path with a NUL".to_string())?;
        let handle = unsafe { ottospace_rec_open(path.as_ptr(), width as isize, height as isize) };
        let handle = NonNull::new(handle).ok_or("the video could not be started")?;
        Ok(Self { handle: Some(handle), size: (width, height), last: 0 })
    }

    /// The size every frame must be.
    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    /// One frame of RGBA rows (`size`, no padding), shown from `ms` since the start.
    pub fn frame(&mut self, rgba: &[u8], ms: u64) -> Result<(), String> {
        let (w, h) = self.size;
        let handle = self.handle.ok_or("finished")?;
        if rgba.len() != w * h * 4 {
            return Err("a frame of another size".into());
        }
        let ms_i = i64::try_from(ms).map_err(|_| "a time past any video's")?;
        if !unsafe { ottospace_rec_frame(handle.as_ptr(), rgba.as_ptr(), (w * 4) as isize, ms_i) } {
            return Err("the frame could not be written".into());
        }
        self.last = self.last.max(ms);
        Ok(())
    }

    /// One frame from a pixel buffer (a page's paint: BGRA, any size), fitted into `size` letterboxed,
    /// shown from `ms`.
    ///
    /// # Safety
    /// `buffer` is a live `CVPixelBufferRef`, held for the call.
    pub unsafe fn buffer(&mut self, buffer: NonNull<c_void>, ms: u64) -> Result<(), String> {
        let handle = self.handle.ok_or("finished")?;
        let ms_i = i64::try_from(ms).map_err(|_| "a time past any video's")?;
        // SAFETY: the caller's live buffer; our open handle.
        if !unsafe { ottospace_rec_buffer(handle.as_ptr(), buffer.as_ptr(), ms_i) } {
            return Err("the frame could not be written".into());
        }
        self.last = self.last.max(ms);
        Ok(())
    }

    /// Holds the last frame until `ms` and closes the file: an error if it is not whole.
    pub fn finish(mut self, ms: u64) -> Result<(), String> {
        self.close(ms)
    }

    fn close(&mut self, ms: u64) -> Result<(), String> {
        let handle = self.handle.take().ok_or("finished")?;
        let ms = i64::try_from(ms.max(self.last)).unwrap_or(i64::MAX);
        match unsafe { ottospace_rec_close(handle.as_ptr(), ms) } {
            true => Ok(()),
            false => Err("the video could not be finished".into()),
        }
    }
}

impl Drop for Mp4 {
    fn drop(&mut self) {
        let _ = self.close(self.last);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two frames a second apart and a page's buffer, held to 1.5 s: a whole mp4 (an `ftyp` box first). An odd size is refused.
    #[test]
    fn frames_make_an_mp4() {
        let dir = std::env::temp_dir().join(format!("ottospace-mp4-{}", std::process::id()));
        // Removed when the test ends, pass or fail.
        struct Gone<'a>(&'a std::path::Path);
        impl Drop for Gone<'_> {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(self.0);
            }
        }
        let _gone = Gone(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.mp4");
        let (w, h) = (64, 32);
        let mut mp4 = Mp4::create(&path, (w, h)).expect("a writer");
        let red: Vec<u8> = [255, 0, 0, 255].repeat(w * h);
        let blue: Vec<u8> = [0, 0, 255, 255].repeat(w * h);
        mp4.frame(&red, 0).unwrap();
        mp4.frame(&blue, 1000).unwrap();
        assert!(mp4.frame(&red[..8], 1100).is_err(), "a frame of another size");
        // A page's buffer of another size and shape: fitted in.
        unsafe extern "C" {
            fn CVPixelBufferCreate(
                a: *const c_void,
                w: usize,
                h: usize,
                f: u32,
                o: *const c_void,
                out: *mut *mut c_void,
            ) -> i32;
            fn CFRelease(cf: *const c_void);
        }
        let mut page = std::ptr::null_mut();
        // SAFETY: a new BGRA buffer, released below.
        assert_eq!(
            unsafe {
                CVPixelBufferCreate(
                    std::ptr::null(),
                    100,
                    40,
                    u32::from_be_bytes(*b"BGRA"),
                    std::ptr::null(),
                    &mut page,
                )
            },
            0
        );
        let page = NonNull::new(page).expect("a buffer");
        // SAFETY: live until the release.
        unsafe {
            mp4.buffer(page, 1200).unwrap();
            CFRelease(page.as_ptr());
        }
        mp4.finish(1500).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp", "an mp4");
        assert!(Mp4::create(&path, (63, 32)).is_err());
    }
}
