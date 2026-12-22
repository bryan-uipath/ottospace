//! A made-up module: boats moored in a harbour, by berth.

use std::collections::BTreeMap;

/// A boat and the berth it is moored at.
pub struct Boat {
    pub name: &'static str,
    pub berth: u8,
}

/// Each berth and the boats moored there.
pub fn moorings(boats: &[Boat]) -> BTreeMap<u8, Vec<&str>> {
    let mut berths = BTreeMap::new();
    for boat in boats {
        berths.entry(boat.berth).or_insert_with(Vec::new).push(boat.name);
    }
    berths
}

fn main() {
    let boats = [Boat { name: "Kittiwake", berth: 3 }, Boat { name: "Puffin", berth: 7 }];
    let berths = moorings(&boats);
    println!("{} berths taken", berths.len());
}
