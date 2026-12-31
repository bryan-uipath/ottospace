//! The user's images on their way to a job's agent (`ToWorker::Image`), held until the message they go with. Checked
//! here as an image read from disk is (`ottospace_agents::Image::load`); given to the agent as bytes, never a file.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ottospace_agents::{Image, MAX_IMAGE, Media};
use ottospace_link::msg::JobId;

/// The most one message holds: above the main's own cap.
const MAX_IMAGES: usize = 16;

/// One connection's.
#[derive(Default)]
pub(crate) struct Pictures(Vec<Coming>);

struct Coming {
    of: (JobId, u64),
    /// None: not base64, or past `MAX_IMAGE`.
    bytes: Option<Vec<u8>>,
    whole: bool,
}

impl Pictures {
    /// The next part of `of`'s image, or of its next once that is whole. More than a message holds is not kept.
    pub(crate) fn part(&mut self, of: (JobId, u64), data: &str, last: bool) {
        // One message's at a time: another's were given up.
        self.0.retain(|coming| coming.of == of);
        if self.0.last().is_none_or(|coming| coming.whole) {
            if self.0.len() >= MAX_IMAGES {
                return;
            }
            self.0.push(Coming { of, bytes: Some(Vec::new()), whole: false });
        }
        let Some(coming) = self.0.last_mut() else { return };
        coming.whole = last;
        coming.bytes = coming.bytes.take().zip(STANDARD.decode(data).ok()).and_then(|(mut bytes, more)| {
            bytes.extend(more);
            (bytes.len() as u64 <= MAX_IMAGE).then_some(bytes)
        });
    }

    /// `of`'s images: those whole, and an image by their first bytes.
    pub(crate) fn take(&mut self, of: &(JobId, u64)) -> Vec<Image> {
        let image = |coming: Coming| {
            let bytes = coming.bytes.filter(|_| coming.whole && coming.of == *of)?;
            Some(Image { path: Default::default(), media: Media::sniff(&bytes)?, bytes })
        };
        std::mem::take(&mut self.0).into_iter().filter_map(image).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_messages_whole_images_go_with_it_alone() {
        let of = |op| (JobId("j".into()), op);
        let (png, gif) = (b"\x89PNG made up".to_vec(), b"GIF89a".to_vec());
        let mut all = Pictures::default();
        all.part(of(1), &STANDARD.encode(&png[..5]), false);
        all.part(of(1), &STANDARD.encode(&png[5..]), true);
        all.part(of(1), &STANDARD.encode(b"no image"), true);
        all.part(of(1), "not base64", false);
        all.part(of(1), &STANDARD.encode(&gif), true);
        all.part(of(1), &STANDARD.encode(&gif), true);
        all.part(of(1), &STANDARD.encode(&gif), false);
        let taken: Vec<_> = all.take(&of(1)).into_iter().map(|image| image.bytes).collect();
        assert_eq!(taken, [png, gif.clone()]);
        assert!(all.take(&of(1)).is_empty());
        for _ in 0..=MAX_IMAGES {
            all.part(of(2), &STANDARD.encode(&gif), true);
        }
        assert_eq!(all.take(&of(2)).len(), MAX_IMAGES);
        all.part(of(3), &STANDARD.encode(&gif), true);
        assert!(all.take(&of(4)).is_empty(), "another message's");
    }
}
