//! `DuskTerm` quick-cmds module: named snippets sent to the focused terminal.

use dt_module_api::{
    Activation, ActiveModule, CommandDecl, CommandOutcome, Module, ModuleContext, ModuleManifest,
    PickItem,
};
use serde::Deserialize;

/// Opens the quick command picker.
pub const COMMAND: &str = "quick-cmds.open";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: "quick-cmds",
    name: "Quick commands",
    description: "Send saved snippets to the terminal",
    depends_on: &[],
    activation: &[Activation::OnCommand(COMMAND)],
    commands: &[CommandDecl {
        id: COMMAND,
        title: "Quick commands",
    }],
    default_enabled: true,
    estimated_kib: 16,
};

/// The module instance.
pub static MODULE: QuickCommands = QuickCommands;

/// Holds no state until activated.
pub struct QuickCommands;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Settings {
    commands: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    text: String,
    /// Presses Enter after the text. Off by default, so nothing runs without the user seeing it.
    #[serde(default)]
    run: bool,
}

struct Active;

impl Module for QuickCommands {
    fn manifest(&self) -> &ModuleManifest {
        &MANIFEST
    }

    fn activate(&self, _: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        Ok(Box::new(Active))
    }
}

impl ActiveModule for Active {
    fn run_command(&mut self, _: &str, cx: &mut ModuleContext) -> Result<CommandOutcome, String> {
        let settings: Settings = match cx.settings().clone().try_into() {
            Ok(settings) => settings,
            Err(error) => {
                return Ok(CommandOutcome::Message(format!(
                    "Invalid quick commands: {error}"
                )));
            }
        };
        if settings.commands.is_empty() {
            return Ok(CommandOutcome::Message(
                "No quick commands. Add them under [[module_settings.quick-cmds.commands]]."
                    .to_owned(),
            ));
        }
        let mut items = Vec::with_capacity(settings.commands.len());
        for entry in settings.commands {
            let text = entry.text.trim_end_matches(['\r', '\n']);
            // A newline or escape in the text could run a command without the user pressing Enter.
            if text
                .chars()
                .any(|character| character.is_control() && character != '\t')
            {
                return Ok(CommandOutcome::Message(format!(
                    "Quick command \"{}\" contains control characters. Use one line of plain text.",
                    entry.name
                )));
            }
            items.push(PickItem {
                detail: Some(text.to_owned()),
                text: if entry.run {
                    format!("{text}\r")
                } else {
                    text.to_owned()
                },
                label: entry.name,
            });
        }
        Ok(CommandOutcome::Pick(items))
    }
}
