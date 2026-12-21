//! A made-up module: counts the words of a line.

use std::collections::BTreeMap;

/// Each word of `line` and how often it comes.
pub fn tally(line: &str) -> BTreeMap<&str, usize> {
    let mut counts = BTreeMap::new();
    for word in line.split_whitespace() {
        *counts.entry(word).or_insert(0) += 1;
    }
    counts
}

fn main() {
    let counts = tally("the tide and the moon");
    for (word, n) in &counts {
        println!("{word}: {n}");
    }
}
