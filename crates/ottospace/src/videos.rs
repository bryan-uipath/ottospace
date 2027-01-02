//! Videos on this Mac that Chromium's open build cannot decode (H.264, HEVC), converted as a page
//! asks for one (`ottospace_mac::playable`) and kept until the app quits.

use std::collections::VecDeque;
use std::fs::File;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// What a page is sent: the file, its length and type.
#[derive(Clone)]
pub(crate) struct Video {
    pub(crate) file: Arc<File>,
    pub(crate) len: u64,
    pub(crate) mime: &'static str,
}

/// A file as it was: its device, inode, length and time changed. Written again, it is another.
type Key = (u64, u64, u64, i64, i64);

/// The most the converted videos take on disk: past it the oldest goes. One larger alone is not made.
const KEPT: u64 = 2 << 30;

/// Each file seen, oldest first: its WebM, or None: it is sent as it is.
static SEEN: Mutex<VecDeque<(Key, Option<Video>)>> = Mutex::new(VecDeque::new());
/// One conversion at a time: each uses half the cores.
static TURN: Mutex<()> = Mutex::new(());

fn seen(key: &Key) -> Option<Option<Video>> {
    let seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    seen.iter().find(|(k, _)| k == key).map(|(_, video)| video.clone())
}

fn keep(key: Key, video: Option<Video>) {
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    seen.push_back((key, video));
    let size = |seen: &VecDeque<(Key, Option<Video>)>| -> u64 { seen.iter().flat_map(|(_, v)| v).map(|v| v.len).sum() };
    while seen.len() > 1 && (size(&seen) > KEPT || seen.len() > 1000) {
        seen.pop_front();
    }
}

fn key(meta: &std::fs::Metadata) -> Key {
    (meta.dev(), meta.ino(), meta.len(), meta.mtime(), meta.mtime_nsec())
}

/// `video`, the file at `path`, as Chromium can play it: a WebM made of it, or itself. Takes
/// seconds the first time; `stop`: no one waits for it any more.
pub(crate) fn playable(path: &Path, video: Video, stop: &AtomicBool) -> Video {
    let Ok(meta) = video.file.metadata() else { return video };
    let own = key(&meta);
    if let Some(made) = seen(&own) {
        return made.unwrap_or(video);
    }
    // One Chromium plays waits for no other's turn.
    let Some(open) = ottospace_mac::playable::Playable::open(path) else {
        keep(own, None);
        return video;
    };
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    // Made while this one waited.
    if let Some(made) = seen(&own) {
        return made.unwrap_or(video);
    }
    let stopped = || stop.load(Ordering::Relaxed);
    if stopped() {
        return video;
    }
    let started = std::time::Instant::now();
    let made = nameless().and_then(|to| {
        let size = to.try_clone().ok()?;
        let over = || size.metadata().map_or(true, |meta| meta.len() > KEPT);
        let file = open.webm(to, &|| stopped() || over())?;
        let len = file.metadata().ok()?.len();
        Some(Video { file: Arc::new(file), len, mime: "video/webm" })
    });
    // macOS reads by name: another file put there, or this one written on, is not what was asked for.
    if stopped() || !std::fs::metadata(path).is_ok_and(|now| key(&now) == own) {
        return video;
    }
    if let Some(made) = &made {
        let ms = started.elapsed().as_millis() as u64;
        crate::event_log::event("video_converted", serde_json::json!({ "ms": ms, "from": meta.len(), "to": made.len }));
    }
    keep(own, made.clone());
    made.unwrap_or(video)
}

/// A new file with no name: its space is free once it is let go, a crash too.
fn nameless() -> Option<File> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = format!("ottospace-video-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let path = std::env::temp_dir().join(name);
    let file = File::options().read(true).write(true).create_new(true).open(&path).ok()?;
    std::fs::remove_file(&path).ok()?;
    Some(file)
}

/// The video a page at `page` asks for at `url`, both on this Mac (`file:`), if it may need
/// converting: `file:///w/clip.mp4` → `/w/clip.mp4`. Never for a website's page.
pub(crate) fn asked(page: &str, url: &str) -> Option<PathBuf> {
    let url = url::Url::parse(url).ok().filter(|url| page.starts_with("file:") && url.scheme() == "file")?;
    url.to_file_path().ok().filter(|path| converts(path))
}

/// Whether `path` is named as a kind of file that may hold H.264 or HEVC.
pub(crate) fn converts(path: &Path) -> bool {
    let ext = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default();
    ["mp4", "m4v", "mov"].iter().any(|kind| ext.eq_ignore_ascii_case(kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_page_on_this_mac_gets_a_video_on_it() {
        let page = "file:///w/my%20demo/index.html";
        assert_eq!(asked(page, "file:///w/my%20demo/a.MP4"), Some("/w/my demo/a.MP4".into()));
        assert_eq!(asked(page, "file:///w/a.mov?x#t=2"), Some("/w/a.mov".into()));
        for url in ["file:///w/a.webm", "file:///w/a", "https://example.com/a.mp4", "file://host/a.mp4", "a.mp4"] {
            assert_eq!(asked(page, url), None, "{url}");
        }
        assert_eq!(asked("https://example.com/", "file:///w/a.mp4"), None);
    }

    #[test]
    fn a_file_that_is_no_video_is_sent_as_it_is_and_asked_once() {
        let file = Arc::new(nameless().unwrap());
        let video = Video { file: file.clone(), len: 0, mime: "video/mp4" };
        let sent = playable(Path::new("/no/such.mp4"), video, &AtomicBool::new(false));
        assert!(Arc::ptr_eq(&sent.file, &file) && sent.mime == "video/mp4");
        assert!(matches!(seen(&key(&file.metadata().unwrap())), Some(None)));
    }
}
