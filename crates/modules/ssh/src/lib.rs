//! `DuskTerm` ssh module: an SSH2 client exposing a terminal byte stream.

mod client;
mod known_hosts;

pub use client::{SshAuth, SshConfig, SshError, SshSession, SshTarget, probe_host_key};
pub use known_hosts::{HostKeyStatus, KnownHosts};
