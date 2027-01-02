//! A WebM file as it is written (`playable.rs`): one VP9 track, one Opus track or none, and the
//! index (`Cues`) a seek needs. Its parts are EBML: an id, a length, the bytes.

use std::io::{self, Seek, SeekFrom, Write};

/// A cluster ends at the next key frame, or here: a block's time is 16 bits from its cluster's.
const CLUSTER_MS: u64 = 5000;
/// Opus plays this much before a seek's target, in ns, so its sound is right there.
const PREROLL_NS: u64 = 80_000_000;

pub(crate) struct About {
    pub width: u64,
    pub height: u64,
    pub ms: u64,
    /// Opus's lead-in in samples; None: no sound.
    pub sound: Option<u16>,
}

pub(crate) struct Webm<W> {
    out: W,
    /// Where the segment's bytes start: the index's places are from there.
    start: u64,
    /// The cluster being made: its time, whether it starts with a key frame, its blocks.
    cluster: Option<(u64, bool, Vec<u8>)>,
    /// Each key frame's cluster: its time and place.
    cues: Vec<(u64, u64)>,
}

/// An element: `id`, its length in 8 bytes, `body`.
fn put(into: &mut Vec<u8>, id: u32, body: &[u8]) {
    let id = id.to_be_bytes();
    into.extend(&id[id.iter().position(|b| *b != 0).unwrap_or(3)..]);
    into.extend((body.len() as u64 | 1 << 56).to_be_bytes());
    into.extend(body);
}

fn uint(into: &mut Vec<u8>, id: u32, value: u64) {
    put(into, id, &value.to_be_bytes());
}

fn group(into: &mut Vec<u8>, id: u32, fill: impl FnOnce(&mut Vec<u8>)) {
    let mut body = Vec::new();
    fill(&mut body);
    put(into, id, &body);
}

/// The index's place, said at the segment's start: of one length, written again at the end.
fn seek_head(cues: u64) -> Vec<u8> {
    let mut out = Vec::new();
    group(&mut out, 0x114D_9B74, |head| {
        group(head, 0x4DBB, |seek| {
            put(seek, 0x53AB, &0x1C53_BB6B_u32.to_be_bytes());
            uint(seek, 0x53AC, cues);
        });
    });
    out
}

impl<W: Write + Seek> Webm<W> {
    pub(crate) fn new(mut out: W, about: &About) -> io::Result<Self> {
        let mut head = Vec::new();
        group(&mut head, 0x1A45_DFA3, |b| {
            put(b, 0x4282, b"webm");
            uint(b, 0x4287, 4);
            uint(b, 0x4285, 2);
        });
        // The segment, its length written at the end.
        head.extend(0x1853_8067_u32.to_be_bytes());
        head.extend([0; 8]);
        let start = head.len() as u64;
        head.extend(seek_head(0));
        group(&mut head, 0x1549_A966, |b| {
            uint(b, 0x002A_D7B1, 1_000_000);
            put(b, 0x4489, &(about.ms as f64).to_be_bytes());
            put(b, 0x4D80, b"ottospace");
            put(b, 0x5741, b"ottospace");
        });
        group(&mut head, 0x1654_AE6B, |tracks| {
            group(tracks, 0xAE, |b| {
                uint(b, 0xD7, 1);
                uint(b, 0x73C5, 1);
                uint(b, 0x83, 1);
                put(b, 0x86, b"V_VP9");
                group(b, 0xE0, |b| {
                    uint(b, 0xB0, about.width);
                    uint(b, 0xBA, about.height);
                    // BT.709, video range.
                    group(b, 0x55B0, |b| [0x55B1, 0x55B9, 0x55BA, 0x55BB].into_iter().for_each(|id| uint(b, id, 1)));
                });
            });
            let Some(lead) = about.sound else { return };
            group(tracks, 0xAE, |b| {
                uint(b, 0xD7, 2);
                uint(b, 0x73C5, 2);
                uint(b, 0x83, 2);
                put(b, 0x86, b"A_OPUS");
                // OpusHead: version 1, 2 channels, the lead-in, 48 kHz, no gain, plain stereo.
                let mut opus = b"OpusHead\x01\x02".to_vec();
                opus.extend(lead.to_le_bytes());
                opus.extend(48_000_u32.to_le_bytes());
                opus.extend([0; 3]);
                put(b, 0x63A2, &opus);
                uint(b, 0x56AA, u64::from(lead) * 1_000_000_000 / 48_000);
                uint(b, 0x56BB, PREROLL_NS);
                group(b, 0xE1, |b| {
                    put(b, 0xB5, &48_000_f64.to_be_bytes());
                    uint(b, 0x9F, 2);
                });
            });
        });
        out.write_all(&head)?;
        Ok(Self { out, start, cluster: None, cues: Vec::new() })
    }

    /// A frame's or packet's bytes, shown from `ms`: in time order, video before the sound of its time.
    fn block(&mut self, track: u8, ms: u64, key: bool, data: &[u8]) -> io::Result<()> {
        let new = self.cluster.as_ref().is_none_or(|(at, _, _)| ms >= at + CLUSTER_MS);
        if new || (key && track == 1) {
            self.flush()?;
            self.cluster = Some((ms, key && track == 1, Vec::new()));
        }
        let Some((at, _, blocks)) = &mut self.cluster else { return Ok(()) };
        let from = i16::try_from(ms as i64 - *at as i64).map_err(io::Error::other)?;
        let mut body = vec![0x80 | track];
        body.extend(from.to_be_bytes());
        body.push(if key { 0x80 } else { 0 });
        body.extend(data);
        put(blocks, 0xA3, &body);
        Ok(())
    }

    pub(crate) fn video(&mut self, ms: u64, key: bool, data: &[u8]) -> io::Result<()> {
        self.block(1, ms, key, data)
    }

    pub(crate) fn sound(&mut self, ms: u64, data: &[u8]) -> io::Result<()> {
        self.block(2, ms, true, data)
    }

    fn flush(&mut self) -> io::Result<()> {
        let Some((at, key, blocks)) = self.cluster.take() else { return Ok(()) };
        if key {
            self.cues.push((at, self.out.stream_position()? - self.start));
        }
        let mut out = Vec::new();
        group(&mut out, 0x1F43_B675, |b| {
            uint(b, 0xE7, at);
            b.extend(blocks);
        });
        self.out.write_all(&out)
    }

    /// The index, and its place and the segment's length at the start.
    pub(crate) fn finish(mut self) -> io::Result<W> {
        self.flush()?;
        let cues = self.out.stream_position()? - self.start;
        let mut out = Vec::new();
        group(&mut out, 0x1C53_BB6B, |b| {
            for (ms, place) in &self.cues {
                group(b, 0xBB, |b| {
                    uint(b, 0xB3, *ms);
                    group(b, 0xB7, |b| {
                        uint(b, 0xF7, 1);
                        uint(b, 0xF1, *place);
                    });
                });
            }
        });
        self.out.write_all(&out)?;
        let len = self.out.stream_position()? - self.start;
        self.out.seek(SeekFrom::Start(self.start - 8))?;
        self.out.write_all(&(len | 1 << 56).to_be_bytes())?;
        self.out.write_all(&seek_head(cues))?;
        self.out.flush()?;
        Ok(self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The element at `at`: its id, and where its body starts and ends.
    fn element(bytes: &[u8], at: usize) -> (u32, usize, usize) {
        let width = bytes[at].leading_zeros() as usize + 1;
        let id = bytes[at..at + width].iter().fold(0, |id, b| id << 8 | u32::from(*b));
        let body = at + width + 8;
        let len = u64::from_be_bytes(bytes[at + width..body].try_into().unwrap()) & !(1 << 56);
        (id, body, body + len as usize)
    }

    fn inside(bytes: &[u8], (_, from, to): (u32, usize, usize)) -> Vec<(u32, usize, usize)> {
        let (mut at, mut all) = (from, Vec::new());
        while at < to {
            let found = element(bytes, at);
            at = found.2;
            all.push(found);
        }
        assert_eq!(at, to, "the parts fill their parent");
        all
    }

    #[test]
    fn the_index_points_at_each_key_frames_cluster() {
        let about = About { width: 64, height: 32, ms: 9000, sound: Some(312) };
        let mut webm = Webm::new(io::Cursor::new(Vec::new()), &about).unwrap();
        webm.video(0, true, b"key").unwrap();
        webm.sound(0, b"hum").unwrap();
        webm.video(500, false, b"delta").unwrap();
        webm.video(2000, true, b"key").unwrap();
        // A still picture: the sound goes on past a cluster's most.
        webm.sound(7500, b"hum").unwrap();
        let bytes = webm.finish().unwrap().into_inner();
        let segment = element(&bytes, element(&bytes, 0).2);
        assert_eq!((segment.0, segment.2), (0x1853_8067, bytes.len()));
        let parts = inside(&bytes, segment);
        let ids: Vec<u32> = parts.iter().map(|p| p.0).collect();
        let cluster = 0x1F43_B675;
        assert_eq!(ids, [0x114D_9B74, 0x1549_A966, 0x1654_AE6B, cluster, cluster, cluster, 0x1C53_BB6B]);
        let value = |p: (u32, usize, usize)| u64::from_be_bytes(bytes[p.1..p.2].try_into().unwrap());
        let seek = inside(&bytes, inside(&bytes, parts[0])[0]);
        assert_eq!(element(&bytes, segment.1 + value(seek[1]) as usize), parts[6], "the head finds the index");
        // Two cues: the third cluster starts with sound alone.
        let cues: Vec<_> = inside(&bytes, parts[6]).into_iter().map(|cue| inside(&bytes, cue)).collect();
        assert_eq!(cues.iter().map(|cue| value(cue[0])).collect::<Vec<_>>(), [0, 2000]);
        for (cue, part) in cues.iter().zip(&parts[3..]) {
            let place = value(inside(&bytes, cue[1])[1]) as usize;
            assert_eq!(element(&bytes, segment.1 + place), *part);
        }
    }
}
