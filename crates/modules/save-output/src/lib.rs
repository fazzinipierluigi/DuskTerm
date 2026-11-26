//! `DuskTerm` save-output module: saves what a pane printed to a text file, as the community
//! plugin `tabby-save-output`. The app reads the pane and asks where to save.

mod log;

pub use log::OutputLog;

use dt_module_api::{
    Activation, ActiveModule, CommandDecl, CommandOutcome, Module, ModuleContext, ModuleManifest,
};

/// Saves the focused pane's output.
pub const SAVE: &str = "save-output.save";
/// Starts writing the focused pane's output to a log file.
pub const START_LOG: &str = "save-output.start-log";
/// Stops that log.
pub const STOP_LOG: &str = "save-output.stop-log";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: "save-output",
    name: "Save output",
    description: "Save a pane's output and scrollback to a text file",
    depends_on: &[],
    activation: &[
        Activation::OnCommand(SAVE),
        Activation::OnCommand(START_LOG),
        Activation::OnCommand(STOP_LOG),
    ],
    commands: &[
        CommandDecl {
            id: SAVE,
            title: "Save the output to a file",
        },
        CommandDecl {
            id: START_LOG,
            title: "Start logging the output",
        },
        CommandDecl {
            id: STOP_LOG,
            title: "Stop logging the output",
        },
    ],
    default_enabled: true,
    estimated_kib: 8,
};

pub static MODULE: SaveOutput = SaveOutput;

pub struct SaveOutput;

struct Active;

impl Module for SaveOutput {
    fn manifest(&self) -> &ModuleManifest {
        &MANIFEST
    }

    fn activate(&self, _: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        Ok(Box::new(Active))
    }
}

impl ActiveModule for Active {
    fn run_command(&mut self, _: &str, _: &mut ModuleContext) -> Result<CommandOutcome, String> {
        Ok(CommandOutcome::None)
    }
}

/// The text written: every line, trailing spaces removed, ending with a newline.
#[must_use]
pub fn output_text(lines: &[String]) -> String {
    let mut text: String = lines
        .iter()
        .map(|line| line.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_owned();
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailing_blank_cells_are_dropped() {
        let lines = vec![
            "$ ls   ".to_owned(),
            "a  b".to_owned(),
            String::new(),
            "  ".to_owned(),
        ];
        assert_eq!(output_text(&lines), "$ ls\na  b\n");
    }
}
