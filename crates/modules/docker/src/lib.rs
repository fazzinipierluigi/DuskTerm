//! `DuskTerm` containers module: opens a shell in a running container or a console on a virtual
//! machine, as the community plugin `tabby-docker` does for Docker. [`runtimes`] covers Docker,
//! Podman, Incus, LXD, libvirt and Proxmox through their CLIs; the app lists them off the UI
//! thread, here and on the focused SSH tab's host, and opens the tab. The module id stays
//! `docker` so existing configs keep it on.

pub mod runtimes;

use dt_module_api::{
    Activation, ActiveModule, CommandDecl, CommandOutcome, Module, ModuleContext, ModuleManifest,
};

/// The module id, kept from the Docker-only module for config compatibility.
pub const ID: &str = "docker";

/// Lists running containers and virtual machines to open one.
pub const OPEN: &str = "docker.open";

/// `docker ps` arguments whose output [`parse_ps`] reads.
pub const PS_ARGS: [&str; 3] = ["ps", "--format", "{{.ID}}\t{{.Names}}\t{{.Image}}"];

static MANIFEST: ModuleManifest = ModuleManifest {
    id: ID,
    name: "Containers",
    description: "Open a shell in a running container or virtual machine",
    depends_on: &[],
    activation: &[Activation::OnCommand(OPEN)],
    commands: &[CommandDecl {
        id: OPEN,
        title: "Containers: Open",
    }],
    default_enabled: false,
    estimated_kib: 8,
};

pub static MODULE: Docker = Docker;

pub struct Docker;

struct Active;

impl Module for Docker {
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

/// A running container.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
}

/// Reads `docker ps` with [`PS_ARGS`]. Malformed lines are skipped.
#[must_use]
pub fn parse_ps(output: &str) -> Vec<Container> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let id = parts.next()?.trim();
            let name = parts.next()?.trim();
            let image = parts.next().unwrap_or_default().trim();
            let valid = !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit());
            valid.then(|| Container {
                id: id.to_owned(),
                name: name.to_owned(),
                image: image.to_owned(),
            })
        })
        .collect()
}

/// `docker` arguments that open the container's best shell: bash when present, else sh.
#[must_use]
pub fn exec_args(container_id: &str) -> Vec<String> {
    [
        "exec",
        "-it",
        container_id,
        "sh",
        "-c",
        "command -v bash >/dev/null 2>&1 && exec bash || exec sh",
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ps_output_becomes_containers() {
        let output = "3f2a9c\tweb\tnginx:1.27\nnot hex\tx\ty\n\nab12\tdb\tpostgres\n";
        let containers = parse_ps(output);
        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].name, "web");
        assert_eq!(containers[1].image, "postgres");
        assert_eq!(exec_args("ab12")[2], "ab12");
    }
}
