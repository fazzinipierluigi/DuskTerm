//! Every compiled module must stay inert while disabled.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_module_api::{Activation, Registry};
use duskterm_app::modules::builtin;

fn thread_count() -> usize {
    std::fs::read_dir("/proc/self/task").map_or(0, Iterator::count)
}

#[test]
fn every_disabled_module_is_inert() {
    let before = thread_count();
    let mut registry = Registry::new(builtin()).unwrap();
    registry.startup().unwrap();
    let manifests: Vec<_> = builtin()
        .into_iter()
        .map(|module| module.manifest().id)
        .collect();
    for module in builtin() {
        for event in module.manifest().activation {
            registry.dispatch(*event).unwrap();
        }
        for command in module.manifest().commands {
            registry
                .dispatch(Activation::OnCommand(command.id))
                .unwrap();
            assert!(registry.run_command(command.id).is_err());
        }
    }
    for id in manifests {
        assert!(!registry.is_active(id), "{id} activated while disabled");
    }
    assert!(registry.commands().is_empty());
    assert!(registry.profile_entries().is_empty());
    assert_eq!(thread_count(), before);
}
