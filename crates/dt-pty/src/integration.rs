//! Optional shell integration, injected without modifying user configuration.

use crate::session::PtyError;
use crate::shell::CommandSpec;
use std::fs;
use std::path::Path;

const BASH: &str = include_str!("../../../assets/shell/duskterm.bash");
const ZSH: &str = include_str!("../../../assets/shell/duskterm.zsh");
const FISH: &str = include_str!("../../../assets/shell/duskterm.fish");
const POWERSHELL: &str = include_str!("../../../assets/shell/duskterm.ps1");

fn write(path: &Path, content: &str) -> Result<(), PtyError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| PtyError::Integration(error.to_string()))?;
    }
    fs::write(path, content).map_err(|error| PtyError::Integration(error.to_string()))
}

fn shell_name(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    name.strip_suffix(".exe")
        .unwrap_or(name)
        .trim_start_matches('-')
        .to_ascii_lowercase()
}

/// Adds integration to an interactive shell. Other commands are returned unchanged.
///
/// # Errors
/// Returns [`PtyError::Integration`] if the scripts cannot be written to `dir`.
pub fn inject_integration(mut spec: CommandSpec, dir: &Path) -> Result<CommandSpec, PtyError> {
    if !spec.args.is_empty() {
        return Ok(spec);
    }
    match shell_name(&spec.program).as_str() {
        "bash" => {
            let script = dir.join("duskterm.bash");
            write(&script, BASH)?;
            spec.args = vec!["--rcfile".to_owned(), script.display().to_string()];
        }
        "zsh" => {
            let zdotdir = dir.join("zsh");
            write(&zdotdir.join(".zshenv"), ZSH)?;
            if let Ok(original) = std::env::var("ZDOTDIR") {
                spec.env.push(("DUSKTERM_ZDOTDIR".to_owned(), original));
            }
            spec.env
                .push(("ZDOTDIR".to_owned(), zdotdir.display().to_string()));
        }
        "fish" => {
            let data = dir.join("fish-data");
            write(&data.join("fish/vendor_conf.d/duskterm.fish"), FISH)?;
            let inherited = std::env::var("XDG_DATA_DIRS")
                .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned());
            spec.env.push((
                "XDG_DATA_DIRS".to_owned(),
                format!("{}:{inherited}", data.display()),
            ));
        }
        "pwsh" | "powershell" => {
            let script = dir.join("duskterm.ps1");
            write(&script, POWERSHELL)?;
            let quoted = script.display().to_string().replace('\'', "''");
            spec.args = vec![
                "-NoExit".to_owned(),
                "-Command".to_owned(),
                format!(". '{quoted}'"),
            ];
        }
        _ => {}
    }
    Ok(spec)
}
