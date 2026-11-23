use module_api::sample::{Sample, thread_exists, thread_gone};
use module_api::{Activation, ActiveModule, Module, ModuleContext, ModuleError, ModuleManifest, Registry};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn sample(depends_on: &'static [&'static str]) -> &'static Sample {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    Sample::leak(&format!("m{n}"), &[Activation::OnCommand("sample.open")], depends_on, 1024)
}

#[test]
fn disabled_module_never_activates() {
    let module = sample(&[]);
    let mut registry = Registry::new(vec![module], []).unwrap();
    registry.startup().unwrap();
    assert_eq!(module.activations(), 0);
    assert!(!registry.is_active(module.id()));
}

#[test]
fn disabled_module_ignores_activation_event() {
    let module = sample(&[]);
    let mut registry = Registry::new(vec![module], []).unwrap();
    registry.dispatch(Activation::OnCommand("sample.open")).unwrap();
    assert_eq!(module.activations(), 0);
}

#[test]
fn disabled_module_has_no_thread() {
    let module = sample(&[]);
    let mut registry = Registry::new(vec![module], []).unwrap();
    registry.startup().unwrap();
    registry.dispatch(Activation::OnCommand("sample.open")).unwrap();
    assert!(!thread_exists(module.thread_name()));
}

#[test]
fn enabled_module_activates_on_event_only() {
    let module = sample(&[]);
    let mut registry = Registry::new(vec![module], [module.id()]).unwrap();
    registry.startup().unwrap();
    assert_eq!(module.activations(), 0, "enabled module stays inert until its event");
    registry.dispatch(Activation::OnCommand("other")).unwrap();
    assert_eq!(module.activations(), 0);
    registry.dispatch(Activation::OnCommand("sample.open")).unwrap();
    registry.dispatch(Activation::OnCommand("sample.open")).unwrap();
    assert_eq!(module.activations(), 1);
    assert!(registry.is_active(module.id()));
}

#[test]
fn deactivate_releases_tasks_and_buffers() {
    let module = sample(&[]);
    let mut registry = Registry::new(vec![module], [module.id()]).unwrap();
    registry.dispatch(Activation::OnCommand("sample.open")).unwrap();
    assert!(thread_exists(module.thread_name()));
    let buffer = module.buffer_probe();
    assert!(buffer.upgrade().is_some());
    registry.disable(module.id()).unwrap();
    assert!(!registry.is_active(module.id()));
    assert!(thread_gone(module.thread_name()));
    assert!(buffer.upgrade().is_none());
    assert!(registry.context().commands().is_empty());
}

#[test]
fn hot_enable_activates_on_next_event() {
    let module = sample(&[]);
    let mut registry = Registry::new(vec![module], []).unwrap();
    registry.enable(module.id()).unwrap();
    assert_eq!(module.activations(), 0);
    registry.dispatch(Activation::OnCommand("sample.open")).unwrap();
    assert_eq!(module.activations(), 1);
}

#[test]
fn disabling_dependency_deactivates_dependents() {
    let base = sample(&[]);
    let id: &'static str = base.id();
    let dependent = sample(Box::leak(vec![id].into_boxed_slice()));
    let mut registry = Registry::new(vec![base, dependent], [base.id(), dependent.id()]).unwrap();
    registry.dispatch(Activation::OnCommand("sample.open")).unwrap();
    assert!(registry.is_active(dependent.id()));
    registry.disable(base.id()).unwrap();
    assert!(!registry.is_active(dependent.id()));
    assert!(thread_gone(dependent.thread_name()));
}

#[test]
fn unknown_dependency_is_rejected() {
    let module = sample(&["missing"]);
    assert!(Registry::new(vec![module], [module.id()]).is_err());
}

#[test]
fn disabled_module_rss_delta_in_noise() {
    let run = |mode: &str| -> i64 {
        let output = Command::new(env!("CARGO_BIN_EXE_rss_probe")).arg(mode).output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().parse().unwrap()
    };
    let disabled = (0..5).map(|_| run("disabled")).max().unwrap();
    let enabled = (0..5).map(|_| run("enabled")).min().unwrap();
    assert!(disabled < 256, "disabled module added {disabled} KiB");
    assert!(enabled > 4096, "positive control added only {enabled} KiB");
}

struct Failing;

static FAILING: ModuleManifest = ModuleManifest {
    id: "failing",
    name: "Failing",
    description: "Always fails to activate",
    depends_on: &[],
    activation: &[Activation::OnCommand("sample.open")],
    default_enabled: false,
    settings_schema: None,
};

impl Module for Failing {
    fn manifest(&self) -> &'static ModuleManifest {
        &FAILING
    }

    fn activate(&self, _cx: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        Err("boom".to_owned())
    }
}

#[test]
fn failed_activation_does_not_block_other_modules() {
    static MODULE: Failing = Failing;
    let healthy = sample(&[]);
    let mut registry = Registry::new(vec![&MODULE, healthy], ["failing", healthy.id()]).unwrap();
    let error = registry.dispatch(Activation::OnCommand("sample.open")).unwrap_err();
    assert!(matches!(error, ModuleError::Activations(ref failures) if failures.len() == 1));
    assert!(registry.is_active(healthy.id()));
    assert!(!registry.is_active("failing"));
}
