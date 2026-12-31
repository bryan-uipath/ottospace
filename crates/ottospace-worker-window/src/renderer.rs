//! What the app's city renderer (`build.rs` copies it) asks of the app: its look, on the dark
//! theme, and its review layer, with no change in it (the dashboard lights files instead).

pub(crate) mod look {
    use ottospace_core::review::Status;
    use ottospace_core::theme::{Theme, Token};

    pub(crate) struct Rgba {
        pub(crate) r: f32,
        pub(crate) g: f32,
        pub(crate) b: f32,
    }

    pub(crate) fn hex(token: Token) -> u32 {
        theme().hex(token)
    }

    pub(crate) fn theme() -> &'static Theme {
        &Theme::DARK
    }

    pub(crate) fn change(status: Status) -> u32 {
        status.colour()
    }

    pub(crate) fn by_day(hex: u32) -> u32 {
        hex
    }

    pub(crate) fn rgb(hex: u32) -> Rgba {
        let c = |shift: u32| (hex >> shift & 0xff) as f32 / 255.;
        Rgba { r: c(16), g: c(8), b: c(0) }
    }

    pub(crate) mod on_dark {
        pub(crate) use super::hex;
    }
}

pub(crate) mod city {
    use ottospace_core::city_layers::Rest;
    use ottospace_core::review::File;

    #[derive(Default)]
    pub(crate) struct Changes;

    impl Changes {
        pub(crate) fn file(&self, _: &str) -> Option<&File> {
            None
        }

        pub(crate) fn kept(&self, _: &str, _: Rest) -> f32 {
            1.
        }
    }
}
