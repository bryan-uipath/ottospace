//! A made-up module: a season's seabird counts, by colony and week.

use std::collections::BTreeMap;

/// Colonies counted, with the long note each was logged under: the counters read it at the cliff top before every count, so it is kept whole on one line.
pub const COLONIES: [(&str, &str); 3] = [("Bempton", "north cliffs, counted from the second viewing point at low tide"), ("Fowlsheugh", "south ledges, counted by boat when the swell allows it"), ("Noss", "the whole east face, counted from the sound")];

/// Week 1: the puffin count, with the week before's for comparison.
pub fn week_1(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 37;
    let before = counts.insert("puffin", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 2: the gannet count, with the week before's for comparison.
pub fn week_2(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 74;
    let before = counts.insert("gannet", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 3: the fulmar count, with the week before's for comparison.
pub fn week_3(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 111;
    let before = counts.insert("fulmar", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 4: the razorbill count, with the week before's for comparison.
pub fn week_4(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 148;
    let before = counts.insert("razorbill", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 5: the guillemot count, with the week before's for comparison.
pub fn week_5(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 185;
    let before = counts.insert("guillemot", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 6: the shag count, with the week before's for comparison.
pub fn week_6(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 222;
    let before = counts.insert("shag", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 7: the cormorant count, with the week before's for comparison.
pub fn week_7(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 259;
    let before = counts.insert("cormorant", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 8: the tern count, with the week before's for comparison.
pub fn week_8(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 296;
    let before = counts.insert("tern", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 9: the skua count, with the week before's for comparison.
pub fn week_9(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 333;
    let before = counts.insert("skua", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 10: the kittiwake count, with the week before's for comparison.
pub fn week_10(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 370;
    let before = counts.insert("kittiwake", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 11: the puffin count, with the week before's for comparison.
pub fn week_11(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 407;
    let before = counts.insert("puffin", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 12: the gannet count, with the week before's for comparison.
pub fn week_12(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 444;
    let before = counts.insert("gannet", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 13: the fulmar count, with the week before's for comparison.
pub fn week_13(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 481;
    let before = counts.insert("fulmar", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 14: the razorbill count, with the week before's for comparison.
pub fn week_14(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 18;
    let before = counts.insert("razorbill", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 15: the guillemot count, with the week before's for comparison.
pub fn week_15(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 55;
    let before = counts.insert("guillemot", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 16: the shag count, with the week before's for comparison.
pub fn week_16(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 92;
    let before = counts.insert("shag", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 17: the cormorant count, with the week before's for comparison.
pub fn week_17(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 129;
    let before = counts.insert("cormorant", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 18: the tern count, with the week before's for comparison.
pub fn week_18(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 166;
    let before = counts.insert("tern", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 19: the skua count, with the week before's for comparison.
pub fn week_19(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 203;
    let before = counts.insert("skua", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 20: the kittiwake count, with the week before's for comparison.
pub fn week_20(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 240;
    let before = counts.insert("kittiwake", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 21: the puffin count, with the week before's for comparison.
pub fn week_21(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 277;
    let before = counts.insert("puffin", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 22: the gannet count, with the week before's for comparison.
pub fn week_22(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 314;
    let before = counts.insert("gannet", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 23: the fulmar count, with the week before's for comparison.
pub fn week_23(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 351;
    let before = counts.insert("fulmar", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 24: the razorbill count, with the week before's for comparison.
pub fn week_24(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 388;
    let before = counts.insert("razorbill", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 25: the guillemot count, with the week before's for comparison.
pub fn week_25(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 425;
    let before = counts.insert("guillemot", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 26: the shag count, with the week before's for comparison.
pub fn week_26(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 462;
    let before = counts.insert("shag", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 27: the cormorant count, with the week before's for comparison.
pub fn week_27(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 499;
    let before = counts.insert("cormorant", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 28: the tern count, with the week before's for comparison.
pub fn week_28(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 36;
    let before = counts.insert("tern", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 29: the skua count, with the week before's for comparison.
pub fn week_29(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 73;
    let before = counts.insert("skua", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

/// Week 30: the kittiwake count, with the week before's for comparison.
pub fn week_30(counts: &mut BTreeMap<&'static str, u32>) -> u32 {
    let seen = 110;
    let before = counts.insert("kittiwake", seen).unwrap_or(0);
    seen.saturating_sub(before)
}

fn main() {
    let mut counts = BTreeMap::new();
    let rise = week_1(&mut counts) + week_2(&mut counts);
    println!("{rise} more birds");
}
