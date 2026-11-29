//! Every compiled module must stay inert while disabled.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_module_api::{Activation, Registry};

use duskterm_app::modules::builtin;

#[test]
fn every_disabled_module_is_inert() {
    #[cfg(target_os = "linux")]
    let before = proc_figures::thread_count();
    let mut registry = Registry::new(builtin()).unwrap();
    registry.startup().unwrap();
    let manifests: Vec<_> = builtin()
        .into_iter()
        .map(|module| module.manifest().id)
        .collect();
    // Modules that start work of their own when on must be covered here too.
    #[cfg(feature = "updater")]
    assert!(manifests.contains(&"updater"), "{manifests:?}");
    // On by default (owner, 2026-11-29); it activates only on its command, so startup still
    // starts nothing for it.
    #[cfg(feature = "updater")]
    assert!(
        builtin()
            .iter()
            .find(|module| module.manifest().id == "updater")
            .unwrap()
            .manifest()
            .default_enabled,
        "the updater is on by default"
    );
    // The stats bar samples and opens SSH channels only while its module is on.
    #[cfg(feature = "stats")]
    assert!(manifests.contains(&"stats"), "{manifests:?}");
    #[cfg(feature = "stats")]
    assert!(
        !builtin()
            .iter()
            .find(|module| module.manifest().id == "stats")
            .unwrap()
            .manifest()
            .default_enabled,
        "the stats bar is off by default"
    );
    // tmux runs processes and SSH exec channels only when one of its commands is chosen.
    #[cfg(feature = "tmux")]
    assert!(manifests.contains(&"tmux"), "{manifests:?}");
    #[cfg(feature = "tmux")]
    assert!(
        !builtin()
            .iter()
            .find(|module| module.manifest().id == "tmux")
            .unwrap()
            .manifest()
            .default_enabled,
        "tmux is off by default"
    );
    // AI harnesses read versions and run installs only when their page or command is used.
    #[cfg(feature = "harness")]
    assert!(manifests.contains(&"harness"), "{manifests:?}");
    #[cfg(feature = "harness")]
    assert!(
        !builtin()
            .iter()
            .find(|module| module.manifest().id == "harness")
            .unwrap()
            .manifest()
            .default_enabled,
        "AI harnesses are off by default"
    );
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
    #[cfg(target_os = "linux")]
    assert_eq!(proc_figures::thread_count(), before);
    drop(registry);
    #[cfg(target_os = "linux")]
    proc_figures::disabled_modules_cost_no_memory();
}

/// Thread and RSS figures read from `/proc`, which only Linux has. The registry checks above run
/// on every platform; these measure the "no threads, no allocations" rule where it can be read.
#[cfg(target_os = "linux")]
mod proc_figures {
    use super::builtin;
    use dt_module_api::{
        Activation, ActiveModule, CommandDecl, CommandOutcome, Module, ModuleContext,
        ModuleManifest, Registry,
    };

    const NOISE_KIB: i64 = 120;
    const BALLAST: usize = 8 * 1024 * 1024;

    static BALLAST_MANIFEST: ModuleManifest = ModuleManifest {
        id: "ballast",
        name: "Ballast",
        description: "",
        depends_on: &[],
        activation: &[Activation::OnCommand("ballast.run")],
        commands: &[CommandDecl {
            id: "ballast.run",
            title: "Ballast",
        }],
        default_enabled: false,
        estimated_kib: 8192,
    };

    static BALLAST_MODULE: Ballast = Ballast;

    struct Ballast;
    struct ActiveBallast(Vec<u8>);

    impl Module for Ballast {
        fn manifest(&self) -> &ModuleManifest {
            &BALLAST_MANIFEST
        }

        fn activate(&self, _: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
            Ok(Box::new(ActiveBallast(vec![1; BALLAST])))
        }
    }

    impl ActiveModule for ActiveBallast {
        fn run_command(
            &mut self,
            _: &str,
            _: &mut ModuleContext,
        ) -> Result<CommandOutcome, String> {
            Ok(CommandOutcome::Message(self.0.len().to_string()))
        }
    }

    fn rss_kib() -> i64 {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = status
            .lines()
            .find(|line| line.starts_with("VmRSS:"))
            .unwrap();
        line.split_whitespace().nth(1).unwrap().parse().unwrap()
    }

    fn disabled_lifecycle(modules: Vec<&'static dyn Module>) {
        let mut registry = Registry::new(modules).unwrap();
        registry.startup().unwrap();
        assert!(registry.run_command("ballast.run").is_err());
    }

    pub(super) fn thread_count() -> usize {
        std::fs::read_dir("/proc/self/task").map_or(0, Iterator::count)
    }

    pub(super) fn disabled_modules_cost_no_memory() {
        let with_ballast = || {
            let mut modules = builtin();
            modules.push(&BALLAST_MODULE);
            modules
        };
        disabled_lifecycle(with_ballast());
        let rss = rss_kib();
        disabled_lifecycle(with_ballast());
        assert!(
            rss_kib() - rss <= NOISE_KIB,
            "a disabled module raised RSS by {} KiB",
            rss_kib() - rss
        );

        let mut active = Registry::new(with_ballast()).unwrap();
        active.set_enabled("ballast", true).unwrap();
        active.run_command("ballast.run").unwrap();
        assert!(
            rss_kib() - rss >= 4096,
            "the positive control did not raise RSS"
        );
    }
}
