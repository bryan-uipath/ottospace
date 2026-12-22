//! A picture in the file viewer: decoded off the main thread with the `image` crate under limits
//! (`viewer::MAX_PIXELS`; a hostile file is said, never a crash), each frame as GPUI's
//! `RenderImage`, then drawn fitted or zoomed over a checker, with its size in the pane's foot. An
//! animation's frames are timed here and shown only while its pane is on show; one too long to
//! keep decoded plays from a `Stream`, a few frames ahead.

use std::cell::RefCell;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::time::{Duration, Instant};

use gpui::RenderImage;
use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, Frame, ImageDecoder, ImageFormat, ImageReader, Limits};
use ottospace_core::viewer::{MAX_FRAME_PIXELS, MAX_PIXELS, Read};

/// The longest side decoded, in pixels: GPUI's atlas holds no texture wider or taller.
const MAX_SIDE: u32 = 16_384;
/// The most frames kept of an animation: past it, it streams (security review: a small file of
/// many tiny frames).
const MAX_FRAMES: usize = 1000;
/// What a frame costs at least against `MAX_PIXELS`, however small: its own keeping.
const FRAME_COST: u64 = 4096;
/// The longest an animation decodes before it shows: past it, it streams.
const DECODE_TIME: Duration = Duration::from_secs(5);
/// A frame shown for less than this plays at `SLOW` instead, as browsers do (a GIF's 0 ms).
const FASTEST: Duration = Duration::from_millis(20);
const SLOW: Duration = Duration::from_millis(100);
/// The most frames a stream decodes ahead (fewer of large ones: `MAX_FRAME_PIXELS` together).
const AHEAD: u64 = 8;
/// A stream this late goes on from now (paused, off show, slow to decode), never catching up.
const LATE: Duration = Duration::from_millis(250);
/// How soon to look again for a stream's frame that is due but not decoded yet.
const AGAIN: Duration = Duration::from_millis(8);

/// A decoded picture: its size in pixels and its frames, each with how long it shows.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Every frame; none of one that streams.
    pub(crate) frames: Vec<(Arc<RenderImage>, Duration)>,
    pub(crate) stream: Option<RefCell<Stream>>,
}

/// A long animation, decoded as it plays: a thread keeps a few frames ahead and loops, waiting
/// while none is taken; it ends once this is dropped.
pub(crate) struct Stream {
    ahead: Receiver<Streamed>,
    shown: Streamed,
    /// When the frame on show ends.
    due: Instant,
    /// Frames seen so far, and whether that is all of them (it has looped).
    count: u32,
    whole: bool,
    /// Its decoder ended (a panic): it stands on the frame on show.
    ended: bool,
}

struct Streamed {
    image: Arc<RenderImage>,
    shows: Duration,
    /// Its place in the animation, from 0.
    at: u32,
}

impl Stream {
    /// Decodes `bytes` on a thread of its own; `None` if not even a first frame came. `known`: the
    /// frames it has at least.
    fn start(bytes: &[u8], format: ImageFormat, pixels: u64, known: u32) -> Option<Stream> {
        let bytes: Arc<[u8]> = bytes.into();
        let (send, ahead) = sync_channel((MAX_FRAME_PIXELS / pixels.max(1)).clamp(1, AHEAD) as usize);
        std::thread::spawn(move || std::panic::catch_unwind(|| while pass(&bytes, format, &send) {}));
        let shown = ahead.recv().ok()?;
        Some(Stream { ahead, due: Instant::now() + shown.shows, shown, count: known, whole: false, ended: false })
    }

    /// Moves to the frame `now` shows, if decoded; the frames it leaves, to go from GPUI's atlas.
    pub(crate) fn advance(&mut self, now: Instant) -> Vec<Arc<RenderImage>> {
        let mut left = Vec::new();
        if now.saturating_duration_since(self.due) > LATE {
            self.due = now;
        }
        while self.due <= now {
            let next = match self.ahead.try_recv() {
                Ok(next) => next,
                Err(err) => {
                    self.ended = err == TryRecvError::Disconnected;
                    break;
                }
            };
            if next.at == 0 {
                (self.count, self.whole) = (self.shown.at + 1, true);
            }
            self.count = self.count.max(next.at + 1);
            self.due += next.shows;
            left.push(std::mem::replace(&mut self.shown, next).image);
        }
        left
    }

    /// Stands on its frame a while longer: its window is hidden, and nothing more is decoded.
    pub(crate) fn hold(&mut self, now: Instant) {
        self.due = self.due.max(now + LATE);
    }

    /// When to `advance` next; `None` once its decoder ended.
    pub(crate) fn next_change(&self, now: Instant) -> Option<Instant> {
        (!self.ended).then(|| if self.due > now { self.due } else { now + AGAIN })
    }

    pub(crate) fn frame(&self) -> (usize, Arc<RenderImage>) {
        (self.shown.at as usize, self.shown.image.clone())
    }
}

/// One loop of an animation into `send`; false: no more (its reader left, or nothing decodes). A
/// frame that breaks ends the loop, as in a browser: those before it play.
fn pass(bytes: &[u8], format: ImageFormat, send: &SyncSender<Streamed>) -> bool {
    let Ok(Some(frames)) = frames_of(bytes, format) else { return false };
    let mut sent = false;
    for (at, frame) in frames.map_while(Result::ok).enumerate() {
        let shows = shows(&frame);
        if send.send(Streamed { image: render(frame), shows, at: at as u32 }).is_err() {
            return false;
        }
        sent = true;
    }
    sent
}

impl Picture {
    pub(crate) fn animated(&self) -> bool {
        self.frames.len() > 1 || self.stream.is_some()
    }

    /// Its frames, and whether that is all of them: a stream knows once it has looped.
    pub(crate) fn count(&self) -> (u32, bool) {
        match &self.stream {
            Some(stream) => (stream.borrow().count, stream.borrow().whole),
            None => (self.frames.len() as u32, true),
        }
    }

    /// The frame to draw: `at`, or a stream's on show.
    pub(crate) fn image(&self, at: usize) -> Option<Arc<RenderImage>> {
        match &self.stream {
            Some(stream) => Some(stream.borrow().frame().1),
            None => self.frames.get(at).or(self.frames.last()).map(|(image, _)| image.clone()),
        }
    }

    /// The frame on show `elapsed` after it began to play, looping.
    pub(crate) fn frame_at(&self, elapsed: Duration) -> usize {
        let total: Duration = self.frames.iter().map(|(_, shows)| *shows).sum();
        if self.frames.len() < 2 || total.is_zero() {
            return 0;
        }
        let mut left = Duration::from_nanos((elapsed.as_nanos() % total.as_nanos()) as u64);
        for (at, (_, shows)) in self.frames.iter().enumerate() {
            if left < *shows {
                return at;
            }
            left -= *shows;
        }
        0
    }

    /// How long after it began to play the frame after `elapsed` shows.
    pub(crate) fn next_change(&self, elapsed: Duration) -> Option<Duration> {
        let total: Duration = self.frames.iter().map(|(_, shows)| *shows).sum();
        if self.frames.len() < 2 || total.is_zero() {
            return None;
        }
        let loops = elapsed.as_nanos() / total.as_nanos();
        let mut at = Duration::from_nanos((loops * total.as_nanos()) as u64);
        for (_, shows) in &self.frames {
            at += *shows;
            if at > elapsed {
                return Some(at);
            }
        }
        Some(at)
    }
}

/// `bytes` decoded, or what to say instead: `Binary` for no picture format the viewer takes,
/// `TooManyPixels` past the cap, `Broken` for anything its decoder refused (or panicked on).
pub(crate) fn decode(bytes: &[u8]) -> Result<Picture, Read> {
    let format = match image::guess_format(bytes) {
        Ok(
            format @ (ImageFormat::Png
            | ImageFormat::Jpeg
            | ImageFormat::Gif
            | ImageFormat::WebP
            | ImageFormat::Bmp
            | ImageFormat::Tiff),
        ) => format,
        _ => return Err(Read::Binary),
    };
    std::panic::catch_unwind(|| decode_as(bytes, format, Caps::VIEWER)).unwrap_or(Err(Read::Broken))
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(MAX_SIDE), Some(MAX_SIDE));
    // Its colour, and room for what a decoder keeps besides.
    limits.max_alloc = Some(MAX_PIXELS * 4 + (64 << 20));
    limits
}

fn decode_as(bytes: &[u8], format: ImageFormat, caps: Caps) -> Result<Picture, Read> {
    // The header alone, to say its size even past the sides' cap.
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut header = limits();
    (header.max_image_width, header.max_image_height) = (None, None);
    reader.limits(header);
    let (width, height) = reader.into_dimensions().map_err(|_| Read::Broken)?;
    if width == 0 || height == 0 {
        return Err(Read::Broken);
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_PIXELS || width > MAX_SIDE || height > MAX_SIDE {
        return Err(Read::TooManyPixels { width, height, frames: 1 });
    }
    let frames = match frames_of(bytes, format).map_err(|_| Read::Broken)? {
        Some(frames) => match animated(frames, &caps)? {
            Kept::All(frames) => frames,
            // Too long to keep: decoded as it plays, if its frames are not too large for that.
            Kept::Past(frames) if pixels > caps.streamed => {
                return Err(Read::TooManyPixels { width, height, frames });
            }
            Kept::Past(known) => {
                let stream = Stream::start(bytes, format, pixels, known).ok_or(Read::Broken)?;
                return Ok(Picture { width, height, frames: Vec::new(), stream: Some(RefCell::new(stream)) });
            }
        },
        None => {
            let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
            reader.limits(limits());
            vec![still(reader.decode().map_err(|_| Read::Broken)?)]
        }
    };
    if frames.is_empty() {
        return Err(Read::Broken);
    }
    Ok(Picture { width, height, frames, stream: None })
}

/// The frames of a GIF or an animated WebP, decoded as they are taken; `None`: a still picture.
fn frames_of(bytes: &[u8], format: ImageFormat) -> image::ImageResult<Option<image::Frames<'_>>> {
    Ok(match format {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(Cursor::new(bytes))?;
            decoder.set_limits(limits())?;
            Some(decoder.into_frames())
        }
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(Cursor::new(bytes))?;
            decoder.set_limits(limits())?;
            decoder.has_animation().then(|| decoder.into_frames())
        }
        _ => None,
    })
}

fn still(image: image::DynamicImage) -> (Arc<RenderImage>, Duration) {
    (render(Frame::new(image.into_rgba8())), Duration::ZERO)
}

/// What an animation may cost kept whole: pixels over all frames (each at least `FRAME_COST`), frames, time.
struct Caps {
    pixels: u64,
    frames: usize,
    time: Duration,
    /// Past those it streams: the most pixels a frame may then have.
    streamed: u64,
}

impl Caps {
    const VIEWER: Caps = Caps { pixels: MAX_PIXELS, frames: MAX_FRAMES, time: DECODE_TIME, streamed: MAX_FRAME_PIXELS };
}

/// An animation decoded: every frame, or past its caps, with the frames it has at least.
enum Kept {
    All(Vec<(Arc<RenderImage>, Duration)>),
    Past(u32),
}

/// Each frame of an animation, or `Past` at the first over `caps`: the rest is not decoded.
fn animated(frames: image::Frames<'_>, caps: &Caps) -> Result<Kept, Read> {
    let mut kept = Vec::new();
    let mut pixels = 0u64;
    let began = Instant::now();
    for frame in frames {
        let frame = frame.map_err(|_| Read::Broken)?;
        let buffer = frame.buffer();
        pixels += (u64::from(buffer.width()) * u64::from(buffer.height())).max(FRAME_COST);
        let slow = began.elapsed() > caps.time && !kept.is_empty();
        if pixels > caps.pixels || kept.len() >= caps.frames || slow {
            return Ok(Kept::Past(kept.len() as u32 + 1));
        }
        let shows = shows(&frame);
        kept.push((render(frame), shows));
    }
    Ok(Kept::All(kept))
}

/// How long a frame shows.
fn shows(frame: &Frame) -> Duration {
    let (numer, denom) = frame.delay().numer_denom_ms();
    let shows = Duration::from_micros(u64::from(numer) * 1000 / u64::from(denom.max(1)));
    if shows < FASTEST { SLOW } else { shows }
}

/// A frame as GPUI draws it: its colour from RGBA to BGRA.
fn render(mut frame: Frame) -> Arc<RenderImage> {
    for pixel in frame.buffer_mut().chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new([frame]))
}

/// Points a pixel that fit `width` × `height` in `room` (never larger than its own size).
pub(crate) fn fit(room: (f32, f32), width: u32, height: u32) -> f32 {
    let scale = (room.0 / width.max(1) as f32).min(room.1 / height.max(1) as f32);
    if scale.is_finite() && scale > 0. { scale.min(1.) } else { 1. }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder, RgbaImage};

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let pixels = vec![200u8; (width * height * 4) as usize];
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
            .expect("a png");
        out
    }

    fn gif(frames: u32, side: u32, delay_ms: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut out);
            for at in 0..frames {
                let buffer = RgbaImage::from_pixel(side, side, image::Rgba([(at as u8).wrapping_mul(40), 0, 0, 255]));
                let delay = image::Delay::from_numer_denom_ms(delay_ms, 1);
                encoder.encode_frame(Frame::from_parts(buffer, 0, 0, delay)).expect("a frame");
            }
        }
        out
    }

    #[test]
    fn a_picture_decodes_to_bgra_frames_and_a_gif_plays_its_delays() {
        let still = decode(&png(3, 2)).expect("decoded");
        assert_eq!((still.width, still.height, still.frames.len()), (3, 2, 1));
        let spin = decode(&gif(3, 4, 50)).expect("decoded");
        assert_eq!((spin.width, spin.frames.len()), (4, 3));
        assert_eq!(spin.frames[1].1, Duration::from_millis(50));
        assert_eq!(spin.frame_at(Duration::from_millis(60)), 1);
        assert_eq!(spin.frame_at(Duration::from_millis(160)), 0, "it loops");
        assert_eq!(spin.next_change(Duration::from_millis(60)), Some(Duration::from_millis(100)));
        // A 0 ms frame plays at 100 ms, as browsers do.
        assert_eq!(decode(&gif(2, 2, 0)).expect("decoded").frames[0].1, SLOW);
    }

    #[test]
    fn a_broken_huge_or_foreign_file_is_said_never_decoded() {
        assert!(matches!(decode(b"plain text"), Err(Read::Binary)));
        let mut cut = png(40, 40);
        cut.truncate(cut.len() / 2);
        assert!(matches!(decode(&cut), Err(Read::Broken)));
        // A header that claims 20,000 × 20,000 (a BMP's, which has no checksum): refused before a
        // byte of it is decoded.
        let mut huge = Vec::new();
        image::codecs::bmp::BmpEncoder::new(&mut huge)
            .write_image(&[1, 2, 3, 255], 1, 1, image::ExtendedColorType::Rgba8)
            .expect("a bmp");
        huge[18..22].copy_from_slice(&20_000i32.to_le_bytes());
        huge[22..26].copy_from_slice(&20_000i32.to_le_bytes());
        assert!(matches!(decode(&huge), Err(Read::TooManyPixels { width: 20_000, height: 20_000, .. })));
        // Within the pixels but wider than GPUI's atlas holds (review): refused too.
        huge[22..26].copy_from_slice(&100i32.to_le_bytes());
        assert!(matches!(decode(&huge), Err(Read::TooManyPixels { width: 20_000, height: 100, .. })));
        // Frames past the cap together, each costing at least `FRAME_COST`: the third over 2.5 frames' worth.
        let past = |bytes: &[u8], pixels, frames| {
            let decoder = GifDecoder::new(Cursor::new(bytes)).expect("a gif");
            match animated(decoder.into_frames(), &Caps { pixels, frames, ..Caps::VIEWER }).expect("decoded") {
                Kept::Past(frames) => Some(frames),
                Kept::All(_) => None,
            }
        };
        assert_eq!(past(&gif(5, 4, 50), FRAME_COST * 5 / 2, 100), Some(3));
        // Many tiny frames: past the count, or their least cost.
        let many = gif(40, 1, 0);
        assert_eq!(past(&many, MAX_PIXELS, 25), Some(26));
        assert_eq!(past(&many, FRAME_COST * 30, 1000), Some(31));
        assert_eq!(past(&many, MAX_PIXELS, 1000), None);
        // The viewer's own caps on 1,200 tiny frames: it streams, none kept.
        let lots = decode(&gif(1200, 1, 0)).expect("decoded");
        assert!(lots.frames.is_empty() && lots.stream.is_some());
    }

    /// A stream plays every frame in order, loops, then knows its count; a late one goes on from
    /// now; frames too large to stream are said.
    #[test]
    fn a_long_animation_streams_every_frame_and_loops() {
        let bytes = gif(12, 4, 50);
        let mut stream = Stream::start(&bytes, ImageFormat::Gif, 16, 3).expect("a first frame");
        let (mut now, mut seen) = (stream.due, vec![stream.frame().0]);
        assert_eq!((stream.count, stream.whole), (3, false));
        assert!(stream.advance(now - Duration::from_millis(1)).is_empty(), "not due yet");
        while seen.len() < 14 {
            match stream.advance(now).len() {
                // Not decoded yet.
                0 => std::thread::sleep(Duration::from_millis(1)),
                left => {
                    assert_eq!(left, 1);
                    seen.push(stream.frame().0);
                    now = stream.due;
                }
            }
        }
        assert_eq!(seen, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 0, 1]);
        assert_eq!((stream.count, stream.whole), (12, true));
        // A minute paused: one frame on, not a minute of them.
        now += Duration::from_secs(60);
        while stream.advance(now).is_empty() {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!((stream.frame().0, stream.due), (2, now + Duration::from_millis(50)));
        // Held (its window hidden): the same frame, looked at again later.
        let held = stream.due;
        stream.hold(held);
        assert!(stream.advance(held).is_empty());
        assert_eq!(stream.next_change(held), Some(held + LATE));
        // Its decoder gone: it stands still, and asks for no more looks.
        assert!(stream.next_change(now).is_some());
        stream.ahead = sync_channel(1).1;
        assert!(stream.advance(stream.due).is_empty());
        assert_eq!(stream.next_change(stream.due), None);
        // Past what is kept: it streams, or its frames are too large even for that.
        let long = |streamed| decode_as(&bytes, ImageFormat::Gif, Caps { frames: 3, streamed, ..Caps::VIEWER });
        assert!(long(16).is_ok_and(|picture| picture.stream.is_some()));
        assert!(matches!(long(15), Err(Read::TooManyPixels { width: 4, height: 4, frames: 4 })));
    }

    #[test]
    fn a_picture_fits_its_room_and_is_never_enlarged() {
        assert_eq!(fit((400., 300.), 800, 600), 0.5);
        assert_eq!(fit((400., 300.), 40, 30), 1.);
        assert_eq!(fit((0., 0.), 40, 30), 1.);
    }
}
