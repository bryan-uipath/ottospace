//! A video Chromium's open build cannot decode, made one it can: macOS decodes it
//! (`swift/listen/Sources/Play.swift`), libvpx encodes VP9, `webm.rs` writes the file.
//! clip.mp4 (H.264, AAC) → WebM (VP9, Opus).

use std::ffi::{CString, c_char, c_void};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::ptr::NonNull;

use vp9_sys as vpx;

use crate::webm::{About, Webm};

unsafe extern "C" {
    fn ottospace_play_open(path: *const c_char, most: isize, out: *mut i64) -> *mut c_void;
    fn ottospace_play_frame(handle: *mut c_void, planes: *mut *mut c_void, out: *mut i64) -> i32;
    fn ottospace_play_done(handle: *mut c_void);
    fn ottospace_play_sound(handle: *mut c_void, into: *mut u8, most: isize) -> isize;
    fn ottospace_play_close(handle: *mut c_void);
}

/// The longer side at most, in pixels: a wider video is made smaller, as a pane shows it.
const MOST: isize = 2560;
/// A key frame at least this often: a seek decodes from the one before.
const KEY_MS: u64 = 2000;
/// An Opus packet's span, and the most bytes one takes (RFC 6716, three frames).
const PACKET_MS: u64 = 20;
const PACKET: usize = 3828;
/// VP9's quantizer, 0 (best) to 63: small text stays sharp.
const QUALITY: i32 = 24;

struct Player(NonNull<c_void>);

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: our open handle, closed once.
        unsafe { ottospace_play_close(self.0.as_ptr()) }
    }
}

impl Player {
    /// The next 20 ms of sound.
    fn sound<'a>(&mut self, into: &'a mut [u8; PACKET]) -> Option<&'a [u8]> {
        // SAFETY: our open handle; it writes at most `PACKET` bytes.
        let len = unsafe { ottospace_play_sound(self.0.as_ptr(), into.as_mut_ptr(), PACKET as isize) };
        into.get(..usize::try_from(len).ok()?).filter(|packet| !packet.is_empty())
    }
}

struct Encoder(Box<vpx::vpx_codec_ctx_t>);

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: made by `vpx_codec_enc_init_ver`, destroyed once.
        unsafe { vpx::vpx_codec_destroy(&mut *self.0) };
    }
}

impl Encoder {
    fn new(width: u32, height: u32) -> Option<Self> {
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 8) as u32;
        // SAFETY: libvpx's own start: a config filled by it, a zeroed context it fills.
        unsafe {
            let codec = vpx::vpx_codec_vp9_cx();
            let mut config = vpx::vpx_codec_enc_cfg_t::default();
            if vpx::vpx_codec_enc_config_default(codec, &mut config, 0) != vpx::vpx_codec_err_t_VPX_CODEC_OK {
                return None;
            }
            (config.g_w, config.g_h, config.g_threads) = (width, height, threads);
            (config.g_timebase.num, config.g_timebase.den) = (1, 1000);
            config.g_lag_in_frames = 0;
            config.rc_end_usage = vpx::vpx_rc_mode_VPX_Q;
            // Key frames are asked for (`KEY_MS`).
            config.kf_mode = vpx::vpx_kf_mode_VPX_KF_DISABLED;
            let mut context = Box::<vpx::vpx_codec_ctx_t>::default();
            let version = vpx::VPX_ENCODER_ABI_VERSION as i32;
            if vpx::vpx_codec_enc_init_ver(&mut *context, codec, &config, 0, version)
                != vpx::vpx_codec_err_t_VPX_CODEC_OK
            {
                return None;
            }
            let mut encoder = Self(context);
            let set = [
                (vpx::vp8e_enc_control_id_VP8E_SET_CPUUSED, 9),
                (vpx::vp8e_enc_control_id_VP8E_SET_CQ_LEVEL, QUALITY),
                (vpx::vp8e_enc_control_id_VP9E_SET_ROW_MT, 1),
                (vpx::vp8e_enc_control_id_VP9E_SET_TILE_COLUMNS, 2),
                (vpx::vp8e_enc_control_id_VP9E_SET_COLOR_SPACE, vpx::vpx_color_space_VPX_CS_BT_709 as i32),
            ];
            set.into_iter()
                .all(|(id, value)| {
                    vpx::vpx_codec_control_(&mut *encoder.0, id as i32, value) == vpx::vpx_codec_err_t_VPX_CODEC_OK
                })
                .then_some(encoder)
        }
    }

    /// Encodes `image` (None: what is left) and hands each frame made to `each`: its ms, a key frame, its bytes.
    fn encode(
        &mut self,
        image: Option<(&vpx::vpx_image_t, u64, bool)>,
        mut each: impl FnMut(u64, bool, &[u8]) -> Option<()>,
    ) -> Option<()> {
        let (image, ms, key) =
            image.map_or((std::ptr::null(), 0, false), |(image, ms, key)| (image as *const _, ms, key));
        let flags = if key { vpx::VPX_EFLAG_FORCE_KF as _ } else { 0 };
        // SAFETY: a live context and image; the packets are libvpx's until its next call.
        unsafe {
            let good = vpx::vpx_codec_encode(&mut *self.0, image, ms as i64, 1, flags, vpx::VPX_DL_REALTIME as _);
            if good != vpx::vpx_codec_err_t_VPX_CODEC_OK {
                return None;
            }
            let mut at = std::ptr::null();
            while let Some(packet) = vpx::vpx_codec_get_cx_data(&mut *self.0, &mut at).as_ref() {
                if packet.kind == vpx::vpx_codec_cx_pkt_kind_VPX_CODEC_CX_FRAME_PKT {
                    let frame = packet.data.frame;
                    let bytes = std::slice::from_raw_parts(frame.buf.cast::<u8>(), frame.sz);
                    each(frame.pts as u64, frame.flags & vpx::VPX_FRAME_IS_KEY != 0, bytes)?;
                }
            }
        }
        Some(())
    }
}

/// A video that needs converting, opened: nothing of it is decoded yet.
pub struct Playable {
    player: Player,
    about: About,
}

impl Playable {
    /// None: `path` is one Chromium plays itself, or none macOS decodes. Waits on the disk: off the main thread.
    pub fn open(path: &Path) -> Option<Self> {
        let path = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        let mut about = [0_i64; 5];
        // SAFETY: a C string and room for its five numbers.
        let handle = unsafe { ottospace_play_open(path.as_ptr(), MOST, about.as_mut_ptr()) };
        let player = Player(NonNull::new(handle)?);
        let [width, height, ms, sound, lead] = about.map(|n| u64::try_from(n).unwrap_or(0));
        let sound = (sound == 1).then(|| u16::try_from(lead).unwrap_or(0));
        Some(Self { player, about: About { width, height, ms, sound } })
    }

    /// Writes it into `to` as WebM. None: a failure, or `stop` said so (asked at each frame). Takes seconds.
    pub fn webm(self, to: File, stop: &dyn Fn() -> bool) -> Option<File> {
        let Self { mut player, about } = self;
        let (w, h, sound) = (u32::try_from(about.width).ok()?, u32::try_from(about.height).ok()?, about.sound);
        let mut out = Webm::new(BufWriter::new(to), &about).ok()?;
        let mut encoder = Encoder::new(w, h)?;
        let mut packet = [0; PACKET];
        let (mut last, mut key, mut heard) = (None, None, 0);
        loop {
            if stop() {
                return None;
            }
            let (mut planes, mut said) = ([std::ptr::null_mut(); 2], [0_i64; 3]);
            // SAFETY: our open handle, room for its two planes and three numbers.
            match unsafe { ottospace_play_frame(player.0.as_ptr(), planes.as_mut_ptr(), said.as_mut_ptr()) } {
                0 => break,
                1 => {}
                _ => return None,
            }
            // Each after the last: libvpx refuses a time twice (over 1,000 frames a second).
            let at = u64::try_from(said[2]).unwrap_or(0);
            if last.is_some_and(|last| at <= last) {
                // SAFETY: the frame just given.
                unsafe { ottospace_play_done(player.0.as_ptr()) };
                continue;
            }
            last = Some(at);
            let keyed = key.is_none_or(|key| at >= key + KEY_MS);
            if keyed {
                key = Some(at);
            }
            while sound.is_some() && heard < at && !stop() {
                let Some(packet) = player.sound(&mut packet) else { break };
                out.sound(heard, packet).ok()?;
                heard += PACKET_MS;
            }
            let mut image = vpx::vpx_image_t::default();
            // SAFETY: describes the locked planes; libvpx copies them before `encode` returns.
            let made = unsafe {
                vpx::vpx_img_wrap(&mut image, vpx::vpx_img_fmt_VPX_IMG_FMT_NV12, w, h, 1, planes[0].cast());
                image.planes =
                    [planes[0].cast(), planes[1].cast(), planes[1].cast::<u8>().add(1), std::ptr::null_mut()];
                image.stride = [said[0] as i32, said[1] as i32, said[1] as i32, 0];
                let made = encoder.encode(Some((&image, at, keyed)), |ms, key, data| out.video(ms, key, data).ok());
                ottospace_play_done(player.0.as_ptr());
                made
            };
            made?;
        }
        encoder.encode(None, |ms, key, data| out.video(ms, key, data).ok())?;
        while sound.is_some() {
            if stop() {
                return None;
            }
            let Some(packet) = player.sound(&mut packet) else { break };
            out.sound(heard, packet).ok()?;
            heard += PACKET_MS;
        }
        last?;
        out.finish().ok()?.into_inner().ok()
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::FileExt;

    use super::*;

    /// An H.264 mp4 comes out a WebM of its size; a stop, or a file that is no video, gives none.
    #[test]
    fn an_h264_mp4_becomes_a_webm() {
        let dir = std::env::temp_dir().join(format!("ottospace-playable-{}", std::process::id()));
        // Removed when the test ends, pass or fail.
        struct Gone<'a>(&'a Path);
        impl Drop for Gone<'_> {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(self.0);
            }
        }
        let _gone = Gone(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("a.mp4"), dir.join("a.webm"));
        let (w, h) = (320, 180);
        let mut mp4 = crate::mp4::Mp4::create(&from, (w, h)).unwrap();
        for n in 0..10_u8 {
            mp4.frame(&[n * 20, 90, 200, 255].repeat(w * h), u64::from(n) * 100).unwrap();
        }
        mp4.finish(3000).unwrap();
        let made = || File::options().read(true).write(true).create(true).truncate(true).open(&to).unwrap();
        let open = || Playable::open(&from);
        let file = open().unwrap().webm(made(), &|| false).expect("a WebM");
        let mut bytes = vec![0; file.metadata().unwrap().len() as usize];
        file.read_exact_at(&mut bytes, 0).unwrap();
        assert_eq!(bytes[..4], [0x1A, 0x45, 0xDF, 0xA3], "EBML");
        assert!(bytes.windows(5).any(|b| b == b"V_VP9"));
        assert!(open().unwrap().webm(made(), &|| true).is_none(), "stopped");
        std::fs::write(&from, b"not a video").unwrap();
        assert!(open().is_none());
    }
}
