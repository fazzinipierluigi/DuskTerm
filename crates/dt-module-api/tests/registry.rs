//! Module lifecycle and isolation.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_module_api::{
    Activation, ActiveModule, CommandDecl, CommandOutcome, Module, ModuleContext, ModuleError,
    ModuleManifest, ProfileEntry, Registry,
};
use std::sync::Mutex;

struct Probe {
    manifest: ModuleManifest,
    fails: bool,
    log: &'static Mutex<Vec<String>>,
}

struct ActiveProbe {
    id: &'static str,
    log: &'static Mutex<Vec<String>>,
}

impl Module for Probe {
    fn manifest(&self) -> &ModuleManifest {
        &self.manifest
    }

    fn activate(&self, cx: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        self.log
            .lock()
            .unwrap()
            .push(format!("activate {}", self.manifest.id));
        cx.add_profile(ProfileEntry {
            id: format!("{}:p", self.manifest.id),
            name: "P".to_owned(),
        });
        if self.fails {
            return Err("boom".to_owned());
        }
        Ok(Box::new(ActiveProbe {
            id: self.manifest.id,
            log: self.log,
        }))
    }
}

impl ActiveModule for ActiveProbe {
    fn run_command(
        &mut self,
        command: &str,
        _: &mut ModuleContext,
    ) -> Result<CommandOutcome, String> {
        Ok(CommandOutcome::SendText(command.to_owned()))
    }

    fn deactivate(self: Box<Self>, _: &mut ModuleContext) {
        self.log
            .lock()
            .unwrap()
            .push(format!("deactivate {}", self.id));
    }
}

fn log() -> &'static Mutex<Vec<String>> {
    Box::leak(Box::new(Mutex::new(Vec::new())))
}

fn module(
    id: &'static str,
    depends_on: &'static [&'static str],
    activation: &'static [Activation],
    commands: &'static [CommandDecl],
    fails: bool,
    log: &'static Mutex<Vec<String>>,
) -> &'static dyn Module {
    Box::leak(Box::new(Probe {
        manifest: ModuleManifest {
            id,
            name: id,
            description: "",
            depends_on,
            activation,
            commands,
            default_enabled: false,
            estimated_kib: 1,
        },
        fails,
        log,
    }))
}

const CMD: &[CommandDecl] = &[CommandDecl {
    id: "a.run",
    title: "Run A",
}];

#[test]
fn disabled_module_never_activates() {
    let events = log();
    let mut registry = Registry::new(vec![module(
        "a",
        &[],
        &[Activation::OnStartup],
        CMD,
        false,
        events,
    )])
    .unwrap();
    registry.startup().unwrap();
    registry.dispatch(Activation::OnCommand("a.run")).unwrap();
    assert!(registry.run_command("a.run").is_err());
    assert!(events.lock().unwrap().is_empty());
    assert!(!registry.is_active("a"));
}

#[test]
fn event_activates_enabled_module() {
    let events = log();
    let mut registry = Registry::new(vec![module(
        "a",
        &[],
        &[Activation::OnProfileType("ssh")],
        &[],
        false,
        events,
    )])
    .unwrap();
    registry.set_enabled("a", true).unwrap();
    assert!(!registry.is_active("a"), "enabling must stay inert");
    registry
        .dispatch(Activation::OnProfileType("telnet"))
        .unwrap();
    assert!(!registry.is_active("a"));
    registry.dispatch(Activation::OnProfileType("ssh")).unwrap();
    assert!(registry.is_active("a"));
}

#[test]
fn listing_commands_does_not_activate() {
    let events = log();
    let mut registry = Registry::new(vec![module("a", &[], &[], CMD, false, events)]).unwrap();
    assert!(registry.commands().is_empty());
    registry.set_enabled("a", true).unwrap();
    assert_eq!(registry.commands()[0].id, "a.run");
    assert!(events.lock().unwrap().is_empty());
}

#[test]
fn command_activates_lazily() {
    let events = log();
    let mut registry = Registry::new(vec![module("a", &[], &[], CMD, false, events)]).unwrap();
    registry.set_enabled("a", true).unwrap();
    assert_eq!(
        registry.run_command("a.run").unwrap(),
        CommandOutcome::SendText("a.run".to_owned())
    );
    registry.run_command("a.run").unwrap();
    assert_eq!(events.lock().unwrap().len(), 1);
}

#[test]
fn disabled_command_is_rejected() {
    let events = log();
    let mut registry = Registry::new(vec![module("a", &[], &[], CMD, false, events)]).unwrap();
    assert!(matches!(
        registry.run_command("a.run"),
        Err(ModuleError::Disabled(_))
    ));
    assert!(matches!(
        registry.run_command("nope"),
        Err(ModuleError::Unknown(_))
    ));
}

#[test]
fn dependencies_activate_first() {
    let events = log();
    let mut registry = Registry::new(vec![
        module("b", &["a"], &[Activation::OnStartup], &[], false, events),
        module("a", &[], &[], &[], false, events),
    ])
    .unwrap();
    registry.set_enabled("b", true).unwrap();
    registry.startup().unwrap();
    assert!(
        !registry.is_active("b"),
        "a disabled dependency blocks activation"
    );
    registry.set_enabled("a", true).unwrap();
    registry.startup().unwrap();
    assert_eq!(*events.lock().unwrap(), ["activate a", "activate b"]);
}

#[test]
fn disabling_dependency_stops_dependents() {
    let events = log();
    let mut registry = Registry::new(vec![
        module("a", &[], &[], &[], false, events),
        module("b", &["a"], &[Activation::OnStartup], &[], false, events),
    ])
    .unwrap();
    registry.set_enabled("a", true).unwrap();
    registry.set_enabled("b", true).unwrap();
    registry.startup().unwrap();
    registry.set_enabled("a", false).unwrap();
    assert!(!registry.is_active("a") && !registry.is_active("b"));
    let recorded = events.lock().unwrap();
    assert_eq!(recorded[2..], ["deactivate b", "deactivate a"]);
}

#[test]
fn failure_does_not_block_others() {
    let events = log();
    let mut registry = Registry::new(vec![
        module("bad", &[], &[Activation::OnStartup], &[], true, events),
        module("good", &[], &[Activation::OnStartup], &[], false, events),
    ])
    .unwrap();
    registry.set_enabled("bad", true).unwrap();
    registry.set_enabled("good", true).unwrap();
    assert!(registry.startup().is_err());
    assert!(registry.is_active("good"));
    assert!(!registry.is_active("bad"));
    assert_eq!(
        registry.profile_entries().len(),
        1,
        "a failed module leaves no contributions"
    );
}

#[test]
fn unknown_dependency_is_rejected() {
    let result = Registry::new(vec![module("a", &["missing"], &[], &[], false, log())]);
    assert!(matches!(result, Err(ModuleError::UnknownDependency { .. })));
}

#[test]
fn cycle_is_rejected() {
    let events = log();
    let result = Registry::new(vec![
        module("a", &["b"], &[], &[], false, events),
        module("b", &["a"], &[], &[], false, events),
    ]);
    assert!(matches!(result, Err(ModuleError::Cycle(_))));
}

#[test]
fn contributions_are_removed() {
    let events = log();
    let mut registry = Registry::new(vec![module(
        "a",
        &[],
        &[Activation::OnStartup],
        &[],
        false,
        events,
    )])
    .unwrap();
    registry.set_enabled("a", true).unwrap();
    registry.startup().unwrap();
    assert_eq!(registry.profile_entries().len(), 1);
    registry.set_enabled("a", false).unwrap();
    assert!(registry.profile_entries().is_empty());
}

#[test]
fn is_enabled_follows_the_switch() {
    let events = log();
    let mut registry = Registry::new(vec![module("e", &[], &[], CMD, false, events)]).unwrap();
    assert!(!registry.is_enabled("e"));
    registry.set_enabled("e", true).unwrap();
    assert!(registry.is_enabled("e"));
    assert!(!registry.is_enabled("missing"));
}
