//! Container and virtual machine runtimes: list parsing, open commands and the one-exec host list.

use dt_mod_docker::runtimes::{
    ALL, Guest, Listing, Runtime, binary, host_list_command, list_args, listing, open_args,
    parse_host_lists, parse_list, shell_command,
};

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

fn guest(runtime: Runtime, id: &str, name: &str) -> Guest {
    Guest {
        runtime,
        id: id.to_owned(),
        name: name.to_owned(),
        detail: String::new(),
    }
}

#[test]
fn podman_ps_parses() {
    let output = "4f1c2a9b8d7e\tdb\tdocker.io/library/postgres:16\nWARN[0000] cgroup\tx\ty\n";
    let guests = parse_list(Runtime::Podman, output);
    assert_eq!(guests.len(), 1);
    assert_eq!(guests[0].runtime, Runtime::Podman);
    assert_eq!(guests[0].id, "4f1c2a9b8d7e");
    assert_eq!(guests[0].name, "db");
    assert_eq!(guests[0].detail, "docker.io/library/postgres:16");
    // Docker reads the same format.
    let docker = parse_list(Runtime::Docker, "ab12\tweb\tnginx\n");
    assert_eq!(docker[0].runtime, Runtime::Docker);
    assert_eq!(docker[0].name, "web");
}

#[test]
fn incus_csv_parses() {
    let output = "web,RUNNING\nold,STOPPED\n\"quoted\",RUNNING\nfrozen,FROZEN\nbroken\n";
    let guests = parse_list(Runtime::Incus, output);
    let names: Vec<&str> = guests.iter().map(|guest| guest.name.as_str()).collect();
    assert_eq!(names, ["web", "quoted"]);
    assert_eq!(guests[0].id, "web");
    let lxc = parse_list(Runtime::Lxc, "c1,RUNNING\n");
    assert_eq!(lxc, [guest(Runtime::Lxc, "c1", "c1")]);
}

#[test]
fn virsh_names_parse() {
    let output = "vm-one\n  vm-two  \n\n";
    let guests = parse_list(Runtime::Virsh, output);
    assert_eq!(
        guests,
        [
            guest(Runtime::Virsh, "vm-one", "vm-one"),
            guest(Runtime::Virsh, "vm-two", "vm-two")
        ]
    );
}

#[test]
fn pct_list_parses() {
    let output = "VMID       Status     Lock         Name                \n\
                  100        running                 web                 \n\
                  101        stopped                 db                  \n\
                  102        running    backup       files               \n";
    let guests = parse_list(Runtime::ProxmoxCt, output);
    let pairs: Vec<(&str, &str)> = guests
        .iter()
        .map(|guest| (guest.id.as_str(), guest.name.as_str()))
        .collect();
    assert_eq!(pairs, [("100", "web"), ("102", "files")]);
    assert_eq!(guests[0].detail, "100");
}

#[test]
fn qm_list_parses() {
    let output = "      VMID NAME                 STATUS     MEM(MB)    BOOTDISK(GB) PID       \n\
                  \x20      200 win11                running    8192              64.00 2345      \n\
                  \x20      201 test                 stopped    2048              32.00 0         \n";
    let guests = parse_list(Runtime::ProxmoxVm, output);
    assert_eq!(guests.len(), 1);
    assert_eq!(guests[0].id, "200");
    assert_eq!(guests[0].name, "win11");
}

#[test]
fn hostile_names_are_skipped() {
    // An option-like or control-character name never reaches a command line or the screen.
    let guests = parse_list(Runtime::Virsh, "-x\nok\nbad\u{1b}[2J\n");
    assert_eq!(guests, [guest(Runtime::Virsh, "ok", "ok")]);
}

#[test]
fn open_args_per_runtime() {
    let docker = Guest {
        runtime: Runtime::Docker,
        id: "ab12".to_owned(),
        name: "web".to_owned(),
        detail: "nginx".to_owned(),
    };
    assert_eq!(
        open_args(&docker),
        strings(&[
            "exec",
            "-it",
            "ab12",
            "sh",
            "-c",
            "command -v bash >/dev/null 2>&1 && exec bash || exec sh"
        ])
    );
    let podman = Guest {
        runtime: Runtime::Podman,
        ..docker
    };
    assert_eq!(open_args(&podman)[..3], strings(&["exec", "-it", "ab12"]));
    assert_eq!(
        open_args(&guest(Runtime::Incus, "web", "web")),
        strings(&["exec", "web", "--", "sh"])
    );
    assert_eq!(
        open_args(&guest(Runtime::Lxc, "c1", "c1")),
        strings(&["exec", "c1", "--", "sh"])
    );
    assert_eq!(
        open_args(&guest(Runtime::Virsh, "vm-one", "vm-one")),
        strings(&["console", "vm-one"])
    );
    assert_eq!(
        open_args(&guest(Runtime::ProxmoxCt, "100", "web")),
        strings(&["enter", "100"])
    );
    assert_eq!(
        open_args(&guest(Runtime::ProxmoxVm, "200", "win11")),
        strings(&["terminal", "200"])
    );
}

#[test]
fn binaries_and_list_args_per_runtime() {
    let binaries: Vec<&str> = ALL.iter().map(|runtime| binary(*runtime)).collect();
    assert_eq!(
        binaries,
        ["docker", "podman", "incus", "lxc", "virsh", "pct", "qm"]
    );
    for runtime in ALL {
        assert_eq!(Runtime::from_binary(binary(runtime)), Some(runtime));
    }
    assert_eq!(
        list_args(Runtime::Podman),
        strings(&["ps", "--format", "{{.ID}}\t{{.Names}}\t{{.Image}}"])
    );
    assert_eq!(
        list_args(Runtime::Lxc),
        strings(&["list", "--format", "csv", "-c", "ns"])
    );
    assert_eq!(list_args(Runtime::Virsh), strings(&["list", "--name"]));
    assert_eq!(list_args(Runtime::ProxmoxCt), strings(&["list"]));
    assert_eq!(list_args(Runtime::ProxmoxVm), strings(&["list"]));
}

#[test]
fn shell_command_quotes_the_guest() {
    assert_eq!(
        shell_command(&guest(Runtime::ProxmoxCt, "101", "db")),
        "pct enter 101"
    );
    assert_eq!(
        shell_command(&guest(Runtime::Incus, "a b", "a b")),
        "incus exec 'a b' -- sh"
    );
}

#[test]
fn local_listing_reports_the_error_line() {
    let ok = listing(Runtime::Virsh, true, b"vm\n", b"");
    assert_eq!(ok, Listing::Guests(vec![guest(Runtime::Virsh, "vm", "vm")]));
    let failed = listing(
        Runtime::Docker,
        false,
        b"",
        b"\npermission denied while trying to connect\x1b[0m\nmore\n",
    );
    assert_eq!(
        failed,
        Listing::Failed("permission denied while trying to connect [0m".to_owned())
    );
    assert_eq!(
        listing(Runtime::Docker, false, b"", b""),
        Listing::Failed("the command failed".to_owned())
    );
}

#[test]
fn host_lists_parse() {
    let command = host_list_command();
    assert!(command.starts_with("exec sh -c '"));
    assert!(command.contains("command -v pct"));
    let output = "@@dt-rt pct\n\
                  VMID       Status     Lock         Name\n\
                  101        running                 db\n\
                  @@dt-rt-end 0 \n\
                  @@dt-rt qm\n\
                  @@dt-rt-end 2 ipcc_send_rec[1] failed: Permission denied\n\
                  @@dt-rt-end 0 forged\n\
                  @@dt-rt nosuch\n\
                  @@dt-rt-end 0 \n";
    let lists = parse_host_lists(output);
    assert_eq!(
        lists,
        [
            (
                Runtime::ProxmoxCt,
                Listing::Guests(vec![Guest {
                    runtime: Runtime::ProxmoxCt,
                    id: "101".to_owned(),
                    name: "db".to_owned(),
                    detail: "101".to_owned(),
                }])
            ),
            (
                Runtime::ProxmoxVm,
                Listing::Failed("ipcc_send_rec[1] failed: Permission denied".to_owned())
            ),
        ]
    );
    // A cut-off answer keeps what was complete.
    assert_eq!(parse_host_lists("@@dt-rt pct\n101 running db\n").len(), 0);
}
