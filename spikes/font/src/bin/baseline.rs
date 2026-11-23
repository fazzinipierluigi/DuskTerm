//! Same dependencies without embedded fonts, used as the binary size baseline.

fn main() {
    let context = swash::scale::ScaleContext::new();
    drop(context);
    println!("baseline");
}
