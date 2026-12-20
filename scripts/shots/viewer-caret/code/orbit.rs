//! A made-up module: a small orbit simulator.

use std::f64::consts::TAU;

/// A body on a circular orbit.
pub struct Body {
    pub name: &'static str,
    pub radius: f64,
    pub period: f64,
}

impl Body {
    /// Where the body is after `t` seconds, as (x, y).
    pub fn at(&self, t: f64) -> (f64, f64) {
        let angle = TAU * t / self.period;
        (self.radius * angle.cos(), self.radius * angle.sin())
    }

    /// Its speed along the orbit.
    pub fn speed(&self) -> f64 {
        TAU * self.radius / self.period
    }
}

fn main() {
	let moon = Body { name: "moon", radius: 384.4, period: 27.3 };
	for day in 0..4 {
		let (x, y) = moon.at(day as f64);
		println!("{} on day {day}: ({x:.1}, {y:.1})", moon.name);
	}
	println!("speed: {:.2}", moon.speed());
}
