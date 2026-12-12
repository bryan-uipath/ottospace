//! A device's spoken clip (`POST voice`): a WAV file of 16 kHz mono 16-bit PCM, at most a minute.
//! Read here into samples; the shell turns them into words. Nothing keeps the sound.

/// The rate a clip must have: what Apple's recogniser and a headset's microphone both take.
pub const RATE: u32 = 16_000;
/// The longest clip, in seconds.
pub const MAX_SECONDS: usize = 60;
/// The most bytes a clip's request may carry: a minute of samples and room for its header and
/// other chunks (`LIST`).
pub const MAX_BYTES: usize = MAX_SECONDS * RATE as usize * 2 + 4096;

/// Why a clip is refused, as the transport says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not a WAV file, or one cut short: 400.
    Malformed,
    /// Another format than 16 kHz mono 16-bit PCM: 422.
    Format(String),
    /// Over a minute: 413.
    TooLong,
}

/// The samples of a WAV file of 16 kHz mono 16-bit PCM. Chunks other than `fmt ` and `data` are
/// skipped.
pub fn samples(bytes: &[u8]) -> Result<Vec<i16>, Refused> {
    let (Some(b"RIFF"), Some(b"WAVE")) = (bytes.get(0..4), bytes.get(8..12)) else {
        return Err(Refused::Malformed);
    };
    let mut at = 12;
    let mut format = None;
    while let Some(head) = bytes.get(at..at + 8) {
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let body = at + 8;
        let end = body.checked_add(size).filter(|end| *end <= bytes.len());
        match &head[..4] {
            b"fmt " => {
                let fmt = bytes.get(body..body + 16).ok_or(Refused::Malformed)?;
                let word = |i: usize| u16::from_le_bytes([fmt[i], fmt[i + 1]]);
                let rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
                format = Some((word(0), word(2), rate, word(14)));
            }
            b"data" => {
                let (kind, channels, rate, bits) = format.ok_or(Refused::Malformed)?;
                // 1: PCM; 0xFFFE: the extensible header, PCM by its rate and width here.
                if !matches!(kind, 1 | 0xFFFE) || (channels, rate, bits) != (1, RATE, 16) {
                    return Err(Refused::Format(format!(
                        "the clip is {rate} Hz, {channels} channel(s), {bits}-bit: send 16000 Hz mono 16-bit PCM"
                    )));
                }
                // A `data` chunk's size may be unknown (`0xFFFFFFFF`, a stream's): the rest of the
                // file. Else a file cut short, or half a sample, is broken.
                let unknown = size == u32::MAX as usize;
                let end = if unknown { bytes.len() } else { end.ok_or(Refused::Malformed)? };
                let data = &bytes[body..end];
                if !data.len().is_multiple_of(2) {
                    return Err(Refused::Malformed);
                }
                if data.len() / 2 > MAX_SECONDS * RATE as usize {
                    return Err(Refused::TooLong);
                }
                return Ok(data.as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair)).collect());
            }
            _ => {}
        }
        // Chunks are padded to an even size.
        at = end.ok_or(Refused::Malformed)? + size % 2;
    }
    Err(Refused::Malformed)
}

/// A WAV file of `samples` at 16 kHz mono 16-bit: for tests and the CLI client.
pub fn file(samples: &[i16]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_is_its_samples_past_other_chunks() {
        assert_eq!(samples(&file(&[1, -2, 300])), Ok(vec![1, -2, 300]));
        // A `LIST` chunk of odd size, padded, before `data`.
        let mut with_list = file(&[7]);
        let list = [b"LIST".as_slice(), &3u32.to_le_bytes(), b"abc\0"].concat();
        with_list.splice(36..36, list);
        assert_eq!(samples(&with_list), Ok(vec![7]));
    }

    #[test]
    fn another_format_a_broken_file_or_over_a_minute_is_refused() {
        assert_eq!(samples(b"not a wav file at all"), Err(Refused::Malformed));
        let whole = file(&[1, 2, 3]);
        assert_eq!(samples(&whole[..30]), Err(Refused::Malformed), "cut in its header");
        let mut stereo = whole.clone();
        stereo[22] = 2;
        assert!(matches!(samples(&stereo), Err(Refused::Format(why)) if why.contains("2 channel")));
        let mut fast = whole.clone();
        fast[24..28].copy_from_slice(&44_100u32.to_le_bytes());
        assert!(matches!(samples(&fast), Err(Refused::Format(why)) if why.contains("44100 Hz")));
        assert_eq!(samples(&whole[..whole.len() - 2]), Err(Refused::Malformed), "cut in its samples");
        let mut odd = whole.clone();
        odd[40..44].copy_from_slice(&5u32.to_le_bytes());
        assert_eq!(samples(&odd[..odd.len() - 1]), Err(Refused::Malformed), "half a sample");
        // A stream's unknown size: the rest of the file.
        let mut stream = whole.clone();
        stream[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(samples(&stream), Ok(vec![1, 2, 3]));
        let long = file(&vec![0; MAX_SECONDS * RATE as usize + 1]);
        assert_eq!(samples(&long), Err(Refused::TooLong));
        assert!(long.len() <= MAX_BYTES + 2, "a minute and a sample just over the limit");
    }
}
