//! Quick commands module.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_mod_quick_cmds::{COMMAND, MODULE};
use dt_module_api::{CommandOutcome, Registry};
use std::collections::HashMap;

fn run(settings: &str) -> CommandOutcome {
    let mut registry = Registry::new(vec![&MODULE]).unwrap();
    registry.set_settings(HashMap::from([(
        "quick-cmds".to_owned(),
        settings.parse().unwrap(),
    )]));
    registry.set_enabled("quick-cmds", true).unwrap();
    registry.run_command(COMMAND).unwrap()
}

#[test]
fn lists_configured_commands() {
    let outcome = run("[[commands]]\nname = \"Logs\"\ntext = \"tail -f log\"\n");
    let CommandOutcome::Pick(items) = outcome else {
        panic!("expected a picker")
    };
    assert_eq!(items[0].label, "Logs");
    assert_eq!(items[0].text, "tail -f log");
}

#[test]
fn run_flag_adds_enter() {
    let outcome = run("[[commands]]\nname = \"Ls\"\ntext = \"ls\"\nrun = true\n");
    let CommandOutcome::Pick(items) = outcome else {
        panic!("expected a picker")
    };
    assert_eq!(items[0].text, "ls\r");
}

#[test]
fn no_commands_explains_setup() {
    assert!(
        matches!(run(""), CommandOutcome::Message(text) if text.contains("module_settings.quick-cmds"))
    );
}

#[test]
fn invalid_settings_explain_the_problem() {
    assert!(
        matches!(run("commands = 3\n"), CommandOutcome::Message(text) if text.contains("Invalid"))
    );
}

#[test]
fn trailing_newline_does_not_run_the_snippet() {
    let outcome = run("[[commands]]\nname = \"N\"\ntext = '''\ntouch marker\n'''\n");
    let CommandOutcome::Pick(items) = outcome else {
        panic!("expected a picker")
    };
    assert_eq!(items[0].text, "touch marker");
}

#[test]
fn control_characters_are_rejected() {
    for text in ["one\\ntwo", "a\\u001b[31m", "a\\u0003b", "a\\rb"] {
        let outcome = run(&format!(
            "[[commands]]\nname = \"Bad\"\ntext = \"{text}\"\n"
        ));
        assert!(
            matches!(&outcome, CommandOutcome::Message(message) if message.contains("Bad")),
            "{text}: {outcome:?}"
        );
    }
}
