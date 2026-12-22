//! The pairing code: 100 random bits shown on the worker and typed on the main, then a check
//! character (a weighted sum). Crockford's alphabet: no I, L, O or U; `i` and `l` read as 1, `o` as 0; case,
//! spaces and dashes ignored. `K7QF29M-XTA4HJ8-CWD3RNY`.

use std::fmt;

use crate::Key;
use crate::noise::blake2s;

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const SYMBOLS: usize = 20;
/// Its length as typed (the check character too), and the groups it is shown in.
pub const LEN: usize = SYMBOLS + 1;
pub const GROUP: usize = 7;

/// 100 bits: 13 bytes, the last one's low 4 bits zero.
#[derive(Clone, PartialEq, Eq)]
pub struct PairingCode([u8; 13]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeError {
    /// Not 21 characters, after spaces and dashes.
    Length,
    /// A character outside the alphabet.
    Char(char),
    /// A typo: the check character does not match.
    Check,
}

impl PairingCode {
    /// The code made of the caller's 13 random bytes (the last 4 bits unused).
    pub fn from_random(mut bytes: [u8; 13]) -> Self {
        bytes[12] &= 0xf0;
        Self(bytes)
    }

    pub fn parse(text: &str) -> Result<Self, CodeError> {
        let mut symbols = Vec::with_capacity(SYMBOLS + 1);
        for c in text.chars().filter(|c| !c.is_whitespace() && *c != '-') {
            symbols.push(symbol(c).ok_or(CodeError::Char(c))?);
        }
        let Some((&check, data)) = symbols.split_last().filter(|_| symbols.len() == SYMBOLS + 1) else {
            return Err(CodeError::Length);
        };
        if check != check_symbol(data) {
            return Err(CodeError::Check);
        }
        let mut bytes = [0u8; 13];
        for (i, s) in data.iter().enumerate() {
            for bit in 0..5 {
                if s >> (4 - bit) & 1 == 1 {
                    let at = i * 5 + bit;
                    bytes[at / 8] |= 0x80 >> (at % 8);
                }
            }
        }
        Ok(Self(bytes))
    }

    fn symbols(&self) -> [u8; SYMBOLS] {
        let mut out = [0u8; SYMBOLS];
        for (i, s) in out.iter_mut().enumerate() {
            for bit in 0..5 {
                let at = i * 5 + bit;
                *s = *s << 1 | (self.0[at / 8] >> (7 - at % 8) & 1);
            }
        }
        out
    }

    /// The pre-shared key of `XXpsk3`.
    pub(crate) fn psk(&self) -> Key {
        blake2s(&[b"ottospace-pair-v1", &self.0])
    }
}

fn symbol(c: char) -> Option<u8> {
    let c = match c.to_ascii_uppercase() {
        'I' | 'L' => '1',
        'O' => '0',
        c => c,
    };
    ALPHABET.iter().position(|a| char::from(*a) == c).map(|p| p as u8)
}

/// A weighted sum mod 32, the weights odd: every single wrong character is caught, and every
/// swap of two neighbours but those 16 apart.
fn check_symbol(data: &[u8]) -> u8 {
    let sum: usize = data.iter().enumerate().map(|(i, s)| (2 * i + 1) * usize::from(*s)).sum();
    (sum % 32) as u8
}

/// Three groups of seven. Shown on the worker's screen only.
impl fmt::Display for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut all = self.symbols().to_vec();
        all.push(check_symbol(&all));
        let text: Vec<char> = all.iter().map(|s| char::from(ALPHABET[usize::from(*s)])).collect();
        let groups: Vec<String> = text.chunks(GROUP).map(|g| g.iter().collect()).collect();
        f.write_str(&groups.join("-"))
    }
}

/// Never the code: it would reach logs.
impl fmt::Debug for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairingCode(…)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code() -> PairingCode {
        PairingCode::from_random([0x9d, 0x3e, 0x11, 0xa0, 0x5b, 0xc2, 0x77, 0x08, 0xe4, 0x6f, 0x31, 0xd9, 0xff])
    }

    #[test]
    fn round_trips_in_three_groups_of_seven() {
        let text = code().to_string();
        assert_eq!(text.len(), 23);
        assert_eq!(text.split('-').map(str::len).collect::<Vec<_>>(), vec![7, 7, 7]);
        assert_eq!(PairingCode::parse(&text), Ok(code()));
    }

    #[test]
    fn reads_lower_case_spaces_and_look_alikes() {
        let text = code().to_string();
        let typed = text.to_lowercase().replace('-', " ").replace('1', "l").replace('0', "o");
        assert_eq!(PairingCode::parse(&typed), Ok(code()));
    }

    #[test]
    fn a_typo_fails_the_check_and_bad_input_says_why() {
        let text = code().to_string();
        let first = text.chars().next().unwrap();
        let other = if first == 'Z' { 'Y' } else { 'Z' };
        let typo: String = std::iter::once(other).chain(text.chars().skip(1)).collect();
        assert_eq!(PairingCode::parse(&typo), Err(CodeError::Check));
        assert_eq!(PairingCode::parse(&text[..22]), Err(CodeError::Length));
        assert_eq!(PairingCode::parse("U234567-8901234-5678901"), Err(CodeError::Char('U')));
    }

    #[test]
    fn the_documented_example_parses() {
        assert!(PairingCode::parse("K7QF29M-XTA4HJ8-CWD3RNY").is_ok());
    }

    #[test]
    fn every_single_wrong_character_is_caught() {
        let text: Vec<char> = code().to_string().chars().filter(|c| *c != '-').collect();
        for at in 0..text.len() {
            for &c in ALPHABET {
                let c = char::from(c);
                if c != text[at] {
                    let mut typo = text.clone();
                    typo[at] = c;
                    assert!(PairingCode::parse(&typo.iter().collect::<String>()).is_err(), "{at} {c}");
                }
            }
        }
    }

    #[test]
    fn the_unused_bits_do_not_change_the_code_and_debug_hides_it() {
        let mut bytes = code().0;
        bytes[12] |= 0x0f;
        assert_eq!(PairingCode::from_random(bytes), code());
        assert_eq!(format!("{:?}", code()), "PairingCode(…)");
    }
}
