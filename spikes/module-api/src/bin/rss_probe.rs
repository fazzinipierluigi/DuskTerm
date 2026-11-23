//! Prints the RSS added by a registry holding a disabled or activated module, in KiB.

use module_api::sample::Sample;
use module_api::{Activation, Registry};

fn rss_kib() -> i64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("VmRSS:"))
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|value| value.parse().ok())
        })
        .unwrap_or(0)
}

fn main() {
    let enabled = std::env::args().nth(1).as_deref() == Some("enabled");
    let before = rss_kib();
    let module = Sample::leak("probe", &[Activation::OnCommand("sample.open")], &[], 8 * 1024 * 1024);
    let ids: Vec<&'static str> = if enabled { vec![module.id()] } else { Vec::new() };
    let mut registry = Registry::new(vec![module], ids).expect("registry");
    registry.startup().expect("startup");
    registry.dispatch(Activation::OnCommand("sample.open")).expect("dispatch");
    println!("{}", rss_kib() - before);
    drop(registry);
}
