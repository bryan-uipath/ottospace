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

fn made_up_1() -> u32 {
    1
}

fn made_up_2() -> u32 {
    2
}

fn made_up_3() -> u32 {
    3
}

fn made_up_4() -> u32 {
    4
}

fn made_up_5() -> u32 {
    5
}

fn made_up_6() -> u32 {
    6
}

fn made_up_7() -> u32 {
    7
}

fn made_up_8() -> u32 {
    8
}

fn made_up_9() -> u32 {
    9
}

fn made_up_10() -> u32 {
    10
}

fn made_up_11() -> u32 {
    11
}

fn made_up_12() -> u32 {
    12
}

fn made_up_13() -> u32 {
    13
}

fn made_up_14() -> u32 {
    14
}

fn made_up_15() -> u32 {
    15
}

fn made_up_16() -> u32 {
    16
}

fn made_up_17() -> u32 {
    17
}

fn made_up_18() -> u32 {
    18
}

fn made_up_19() -> u32 {
    19
}

