//! Chromium's child processes for web panes (renderer, GPU, utility): each helper app in the
//! web bundle runs this (`scripts/web-bundle`).
use cef::{args::Args, *};
use std::{cell::RefCell, collections::HashSet};

#[path = "../web_scheme.rs"]
mod web_scheme;

/// Takes every `RTC*` and `webkitRTC*` global out, for good (not configurable, not writable): a page
/// of ours has no WebRTC, whose TCP no request handler sees and the dead proxy lets through to 443.
/// Its value, `true`, confirms none is left.
const NO_WEBRTC: &str = r#"for (const name of Object.getOwnPropertyNames(globalThis))
  if (/^(webkit)?RTC/.test(name))
    Object.defineProperty(globalThis, name, { value: undefined, writable: false, configurable: false });
Object.getOwnPropertyNames(globalThis).every(name => !/^(webkit)?RTC/.test(name) || globalThis[name] === undefined)"#;

/// A test run's stand-in for an eval that runs nothing (`OTTOSPACE_E2E_WEBRTC_STAYS`).
static SKIP: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    std::env::var_os("OTTOSPACE_E2E").is_some() && std::env::var_os("OTTOSPACE_E2E_WEBRTC_STAYS").is_some()
});

/// The eval confirmed no WebRTC is left: it said `true` and threw nothing. One that ran nothing
/// (cef 158 with an out-param missing) says nothing.
fn confirmed(said: Option<bool>, threw: bool) -> bool {
    said == Some(true) && !threw
}

thread_local! {
    /// The browsers of pages of ours in this renderer (`web_scheme::OURS`), by id; CEF never reuses one.
    static OURS: RefCell<HashSet<i32>> = RefCell::new(HashSet::new());
}

wrap_app! {
    struct HelperApp;

    impl App {
        fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
            web_scheme::register(registrar);
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(Renderer::new())
        }
    }
}

wrap_render_process_handler! {
    struct Renderer;

    impl RenderProcessHandler {
        fn on_browser_created(&self, browser: Option<&mut Browser>, extra_info: Option<&mut DictionaryValue>) {
            let ours = extra_info.is_some_and(|info| info.bool(Some(&web_scheme::OURS.into())) == 1);
            if let Some(browser) = browser.filter(|_| ours) {
                OURS.with_borrow_mut(|all| all.insert(browser.identifier()));
            }
        }

        // Each frame's global, before its page's first script: also an `about:blank`, `srcdoc` or
        // `data:` frame's, which would otherwise bring a fresh `RTCPeerConnection`.
        fn on_context_created(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            context: Option<&mut V8Context>,
        ) {
            let ours = browser.is_some_and(|browser| OURS.with_borrow(|all| all.contains(&browser.identifier())));
            if let Some(context) = context.filter(|_| ours) {
                // CEF evaluates nothing without both out-params.
                let (mut value, mut thrown) = (None, None);
                if !*SKIP {
                    context.eval(Some(&NO_WEBRTC.into()), None, 0, Some(&mut value), Some(&mut thrown));
                }
                let said = value.filter(|value| value.is_bool() == 1).map(|value| value.bool_value() == 1);
                // Fails closed: unconfirmed, the renderer quits before the frame's first script, with
                // a status of its own; its pages then say they stopped for safety (`web::cef_pages::Local`).
                if !confirmed(said, thrown.is_some()) {
                    // SAFETY: `_exit` ends the process at once, running nothing more of it.
                    unsafe { libc::_exit(ottospace_core::model::web::WEBRTC_EXIT) };
                }
            }
        }
    }
}

fn main() {
    let args = Args::new();
    // Seatbelt first, before Chromium loads: a renderer runs untrusted pages. Held to exit.
    let mut sandbox = sandbox::Sandbox::new();
    sandbox.initialize(args.as_main_args());
    // A helper sits at Frameworks/<name> Helper.app/Contents/MacOS: the framework is three up.
    let Ok(exe) = std::env::current_exe() else { std::process::exit(1) };
    let loader = library_loader::LibraryLoader::new(&exe, true);
    if !loader.load() {
        std::process::exit(1);
    }
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    std::process::exit(execute_process(Some(args.as_main_args()), Some(&mut HelperApp::new()), std::ptr::null_mut()));
}

#[cfg(test)]
mod tests {
    use super::confirmed;

    #[test]
    fn only_a_clean_true_confirms() {
        assert!(confirmed(Some(true), false));
        assert!(!confirmed(None, false), "an eval that ran nothing");
        assert!(!confirmed(Some(false), false), "an RTC global left");
        assert!(!confirmed(Some(true), true), "it threw");
    }
}
