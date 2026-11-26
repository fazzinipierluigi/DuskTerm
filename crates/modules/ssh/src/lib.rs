//! `DuskTerm` ssh module: an SSH2 client exposing a terminal byte stream.

mod client;
mod known_hosts;
mod x11;

pub use client::{
    CancelCheck, JumpHost, LocalForward, PromptReply, PromptRequest, Prompter, SshAuth, SshConfig,
    SshConnection, SshError, SshSession, SshStream, SshTarget, agent_socket, open_subsystem,
    probe_host_key, probe_host_key_via, prompt_reply,
};
pub use known_hosts::{HostKey, HostKeyStatus, KnownHosts, key_family};
pub use x11::{X11Display, X11Target};
