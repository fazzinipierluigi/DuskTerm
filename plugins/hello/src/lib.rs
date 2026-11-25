//! Example DuskTerm plugin. Build: `cargo build --release --target wasm32-unknown-unknown`,
//! then `cargo xtask plugin-component` (see `plugins/README.md`).
//!
//! `hello.spin` and `hello.hog` misbehave on purpose: the sandbox tests use them.

wit_bindgen::generate!({
    path: "../../crates/dt-wasm-host/wit/plugin.wit",
    world: "plugin",
});

use duskterm::plugin::host::log;

struct Hello;

impl Guest for Hello {
    fn commands() -> Vec<Command> {
        vec![
            Command {
                id: "hello.greet".to_owned(),
                title: "Hello: type a greeting".to_owned(),
            },
            Command {
                id: "hello.spin".to_owned(),
                title: "Hello: run forever (sandbox test)".to_owned(),
            },
            Command {
                id: "hello.hog".to_owned(),
                title: "Hello: take 64 MiB (sandbox test)".to_owned(),
            },
        ]
    }

    fn run_command(id: String) -> Action {
        log(&format!("running {id}"));
        match id.as_str() {
            "hello.greet" => Action::TypeText("echo hello from a plugin".to_owned()),
            "hello.spin" => {
                let mut n: u64 = 0;
                loop {
                    n = std::hint::black_box(n.wrapping_add(1));
                }
            }
            "hello.hog" => {
                let block = std::hint::black_box(vec![1u8; 64 * 1024 * 1024]);
                Action::Notify(format!("{} bytes", block.len()))
            }
            _ => Action::None,
        }
    }

    fn on_output(text: String) -> Action {
        if text.contains("error") {
            Action::Notify("The last command printed an error".to_owned())
        } else {
            Action::None
        }
    }
}

export!(Hello);
