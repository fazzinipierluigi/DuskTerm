//! `DuskTerm` binary.

#[hotpath::main]
fn main() -> anyhow::Result<()> {
    duskterm_app::run()
}
