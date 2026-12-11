// Made-up entry point: greets whoever is named.
fn main() {
    let who = std::env::args().nth(1).unwrap_or_else(|| "world".into());
    println!("{}", app::greeting(&who));
}
