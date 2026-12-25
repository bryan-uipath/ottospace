//! How a moon goes round its planet. Every name and number here is made up, and this first line is long enough that a narrow pane has to show it over a few rows.
use crate::tables::Moons;

/// The moon's place after `days`, from the table's epoch; a moon the table does not have is at the planet itself.
pub fn place(moons: &Moons, name: &str, days: f64) -> Option<[f64; 2]> {
    let moon = moons.named(name)?;
    let turns = days / moon.period;
    if turns.is_finite() {
        let angle = (turns.fract() * std::f64::consts::TAU + moon.phase).rem_euclid(std::f64::consts::TAU);
        return Some([moon.distance * angle.cos(), moon.distance * angle.sin()]);
    }
    None
}

// 長い行も折り返す: 漢字は幅が広いので、行の途中で折り返されても文字が切れないことをここで確かめます。
pub const NAMES: [&str; 8] = ["Ostara", "Brume", "Calder", "Drift", "Ember", "Fallow", "Gale", "Hollow"];
