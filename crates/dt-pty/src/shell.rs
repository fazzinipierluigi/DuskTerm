//! Shell command description and detection.

/// A program with arguments and extra environment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Variables of this process's environment the command does not inherit.
    pub env_remove: Vec<String>,
    /// Priority class and memory limit set on the started process (Windows; elsewhere a
    /// wrapper such as `nice` does it).
    pub limits: crate::ProcessLimits,
}

impl CommandSpec {
    /// Creates a command without extra environment.
    pub fn new<I, S>(program: impl Into<String>, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            env: Vec::new(),
            env_remove: Vec::new(),
            limits: crate::ProcessLimits::default(),
        }
    }
}

/// Returns the user's default shell.
#[must_use]
pub fn detect_default_shell() -> CommandSpec {
    #[cfg(windows)]
    let program = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_owned());
    #[cfg(not(windows))]
    let program = std::env::var("SHELL")
        .ok()
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/sh".to_owned());
    CommandSpec::new(program, Vec::<String>::new())
}
