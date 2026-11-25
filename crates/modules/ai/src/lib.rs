//! `DuskTerm` ai module: command policy, redaction, audit, tools and the agent loop.

pub mod agent;
pub mod audit;
pub mod policy;
pub mod provider;
pub mod providers;
pub mod redact;
pub mod tools;

use dt_module_api::{
    Activation, ActiveModule, CommandDecl, CommandOutcome, Module, ModuleContext, ModuleManifest,
};

/// Opens the chat panel bound to the focused pane.
pub const OPEN_CHAT: &str = "ai.chat";
/// Asks about the last command that failed in the focused pane.
pub const EXPLAIN_ERROR: &str = "ai.explain-error";
/// Asks about the selected text.
pub const EXPLAIN_SELECTION: &str = "ai.explain-selection";
/// Asks for a command, which is typed into the prompt without running.
pub const GENERATE_COMMAND: &str = "ai.generate-command";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: "ai",
    name: "AI assistant",
    description: "Chat about the terminal; commands run only after you approve them",
    depends_on: &[],
    activation: &[
        Activation::OnCommand(OPEN_CHAT),
        Activation::OnCommand(EXPLAIN_ERROR),
        Activation::OnCommand(EXPLAIN_SELECTION),
        Activation::OnCommand(GENERATE_COMMAND),
    ],
    commands: &[
        CommandDecl {
            id: OPEN_CHAT,
            title: "AI: Open chat",
        },
        CommandDecl {
            id: EXPLAIN_ERROR,
            title: "AI: Explain the last error",
        },
        CommandDecl {
            id: EXPLAIN_SELECTION,
            title: "AI: Explain the selection",
        },
        CommandDecl {
            id: GENERATE_COMMAND,
            title: "AI: Generate a command",
        },
    ],
    // Off until the user turns it on and chooses a provider.
    default_enabled: false,
    estimated_kib: 256,
};

/// The module. The chat lives in the app; this records activation and commands only.
pub static MODULE: AiModule = AiModule;

pub struct AiModule;

struct Active;

impl Module for AiModule {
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
