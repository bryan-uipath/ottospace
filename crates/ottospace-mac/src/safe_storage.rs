//! What reading a Chromium browser's cookies needs from macOS (`cookie_import` flag): its "Safe
//! Storage" password from the Keychain (macOS asks the user), and CommonCrypto's PBKDF2, AES and
//! SHA-256 to turn it into the key and decrypt with it. Nothing here is kept or written.

use std::ffi::c_void;

/// The browser's Safe Storage password, e.g. service `Chrome Safe Storage`, account `Chrome`.
/// Blocks while macOS's prompt is up: call it off the main thread. Err: refused or not there.
pub fn password(service: &str, account: &str) -> Result<Vec<u8>, String> {
    security_framework::passwords::get_generic_password(service, account).map_err(|e| e.to_string())
}

// CommonCrypto, in libSystem.
unsafe extern "C" {
    fn CCKeyDerivationPBKDF(
        algorithm: u32,
        password: *const u8,
        password_len: usize,
        salt: *const u8,
        salt_len: usize,
        prf: u32,
        rounds: u32,
        derived: *mut u8,
        derived_len: usize,
    ) -> i32;
    fn CCCrypt(
        op: u32,
        algorithm: u32,
        options: u32,
        key: *const c_void,
        key_len: usize,
        iv: *const c_void,
        data_in: *const c_void,
        data_in_len: usize,
        data_out: *mut c_void,
        data_out_available: usize,
        data_out_moved: *mut usize,
    ) -> i32;
    fn CC_SHA256(data: *const c_void, len: u32, md: *mut u8) -> *mut u8;
}

const PBKDF2: u32 = 2;
const PRF_HMAC_SHA1: u32 = 1;
const DECRYPT: u32 = 1;
const AES128: u32 = 0;
const PKCS7: u32 = 1;

/// PBKDF2-HMAC-SHA1 of `password` with `salt`, `rounds` times, 16 bytes: Chromium's key on macOS
/// is `saltysalt` and 1003 rounds.
pub fn pbkdf2_sha1(password: &[u8], salt: &[u8], rounds: u32) -> Option<[u8; 16]> {
    let mut key = [0u8; 16];
    // SAFETY: every pointer is to a live buffer of the length given with it.
    let status = unsafe {
        CCKeyDerivationPBKDF(
            PBKDF2,
            password.as_ptr(),
            password.len(),
            salt.as_ptr(),
            salt.len(),
            PRF_HMAC_SHA1,
            rounds,
            key.as_mut_ptr(),
            key.len(),
        )
    };
    (status == 0).then_some(key)
}

/// AES-128-CBC with PKCS#7 padding, decrypted. None: a wrong key's padding, or a broken input.
pub fn aes128_cbc_decrypt(key: &[u8; 16], iv: &[u8; 16], data: &[u8]) -> Option<Vec<u8>> {
    // CommonCrypto decrypts a part block without an error, into garbage.
    if data.is_empty() || !data.len().is_multiple_of(16) {
        return None;
    }
    let mut out = vec![0u8; data.len() + 16];
    let mut moved = 0usize;
    // SAFETY: every pointer is to a live buffer of the length given with it; `out` has a block more.
    let status = unsafe {
        CCCrypt(
            DECRYPT,
            AES128,
            PKCS7,
            key.as_ptr().cast(),
            key.len(),
            iv.as_ptr().cast(),
            data.as_ptr().cast(),
            data.len(),
            out.as_mut_ptr().cast(),
            out.len(),
            &mut moved,
        )
    };
    (status == 0).then(|| {
        out.truncate(moved);
        out
    })
}

/// SHA-256 of `data`.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut md = [0u8; 32];
    // SAFETY: `md` is the 32 bytes CC_SHA256 writes; `data` is live for its length, which fits a u32
    // (a cookie's host).
    unsafe { CC_SHA256(data.as_ptr().cast(), data.len() as u32, md.as_mut_ptr()) };
    md
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
    }

    /// The vectors were made with OpenSSL, not with this code: `openssl kdf … PBKDF2`, then
    /// `openssl enc -aes-128-cbc` of `sha256("github.com") ‖ "hello"`, IV 16 spaces.
    #[test]
    fn chromiums_key_and_a_value_match_openssls() {
        let key = pbkdf2_sha1(b"made-up-password", b"saltysalt", 1003).unwrap();
        assert_eq!(key.to_vec(), hex("f8759e7f145388ca4cd8d869a219741d"));
        let sealed = hex(concat!(
            "93b27d66d1c0a209ca827832736dc8728f355438ccc2b9277438e5803d501e0d",
            "22a3f9ebaeeed91c1dbbc851280cadad"
        ));
        let plain = aes128_cbc_decrypt(&key, &[b' '; 16], &sealed).unwrap();
        let hash = sha256(b"github.com");
        assert_eq!(hash.to_vec(), hex("3aeb002460381c6f258e8395d3026f571f0d9a76488dcd837639b13aed316560"));
        assert_eq!(&plain[..32], hash);
        assert_eq!(&plain[32..], b"hello");
    }

    #[test]
    fn a_wrong_key_or_a_broken_input_decrypts_nothing() {
        let wrong = pbkdf2_sha1(b"another", b"saltysalt", 1003).unwrap();
        let sealed = hex("93b27d66d1c0a209ca827832736dc8728f355438ccc2b9277438e5803d501e0d");
        let opened = aes128_cbc_decrypt(&wrong, &[b' '; 16], &sealed);
        assert!(opened.is_none_or(|plain| plain.get(32..) != Some(b"hello".as_slice())));
        assert_eq!(aes128_cbc_decrypt(&wrong, &[b' '; 16], b"not a block"), None);
    }
}
