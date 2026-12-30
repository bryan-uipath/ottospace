//! How an agent's beacon over the code city looks, in points: its disc, its light and where that lands. The
//! app draws from these, and the website's pages are built with them (`site-src/build.mjs` reads this file).

/// The ring of its disc, and of its light on the roof.
pub const RING: f32 = 2.;
/// The line down its light's middle, and the dot that ends it (its radius).
pub const LINE: f32 = 1.6;
pub const DOT: f32 = 2.6;
/// How bright its cone of light is at the disc, and where it lands.
pub const CONE_TOP: f32 = 0.55;
pub const CONE_FOOT: f32 = 0.16;
/// The glow round its disc, as CSS's `box-shadow` has it: how far it blurs, and starts inside the edge.
pub const GLOW: f32 = 14.;
pub const GLOW_IN: f32 = 2.;
/// The disc's ground and its letters' size and ink, by night.
pub const GROUND: u32 = 0x0b0b12;
pub const INK: u32 = 0xf4f4f6;
pub const LETTERS: f32 = 13.;
