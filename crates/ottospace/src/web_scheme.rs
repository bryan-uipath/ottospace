//! `ottospace:`, the scheme of ottospace's own pages, registered alike in the app and in each of
//! Chromium's helpers (`bin/web_helper.rs`): a scheme one process does not know breaks its pages.

/// Registers `ottospace:` as a standard scheme (a host, relative URLs); not secure, not past CSP.
pub(crate) fn register(registrar: Option<&mut cef::SchemeRegistrar>) {
    use cef::ImplSchemeRegistrar;
    if let Some(registrar) = registrar {
        let standard = cef::sys::cef_scheme_options_t::CEF_SCHEME_OPTION_STANDARD as i32;
        registrar.add_custom_scheme(Some(&"ottospace".into()), standard);
    }
}
