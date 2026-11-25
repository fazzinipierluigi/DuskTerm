//! The tree of Tabby's profiles settings page, without UI: groups in Tabby's order with their
//! profiles, nested by parent, filtered as Tabby's `isProfileVisible`.

use dt_config::Config;
use dt_core::i18n::tr;
use dt_core::profile_selector::describe;

/// Key of the group of profiles without a group.
pub(crate) const UNGROUPED: &str = "ungrouped";
/// Key of the group of detected shells.
pub(crate) const BUILT_IN: &str = "built-in";
/// Prefix of a group named by a profile but missing from the group list (older configs).
const NAMED: &str = "name:";

/// A detected shell, as the page lists it.
#[derive(Clone, Debug)]
pub(crate) struct BuiltinProfile {
    pub id: String,
    pub name: String,
    pub command: String,
}

/// One line of the tree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum TreeRow {
    Group {
        key: String,
        name: String,
        depth: usize,
        collapsed: bool,
        /// User groups have the pencil and trash buttons.
        editable: bool,
    },
    Profile {
        id: String,
        depth: usize,
        builtin: bool,
    },
}

struct Node {
    key: String,
    name: String,
    parent: Option<String>,
    editable: bool,
    profiles: Vec<(String, String, String, bool)>,
}

/// The group key a profile belongs to.
fn group_key(config: &Config, group: Option<&str>) -> String {
    match group {
        None | Some("") => UNGROUPED.to_owned(),
        Some(id) if config.groups.iter().any(|g| g.id == id) => id.to_owned(),
        Some(name) => format!("{NAMED}{name}"),
    }
}

/// Tabby's filter: the lowercase query found in `name$description`.
fn visible(name: &str, description: &str, filter: &str) -> bool {
    filter.is_empty()
        || format!("{name}${description}")
            .to_lowercase()
            .contains(&filter.to_lowercase())
}

/// The tree's rows in display order.
pub(crate) fn tree_rows(
    config: &Config,
    builtin: &[BuiltinProfile],
    collapsed: &[String],
    filter: &str,
) -> Vec<TreeRow> {
    let mut nodes: Vec<Node> = vec![Node {
        key: UNGROUPED.to_owned(),
        name: tr("Ungrouped").to_owned(),
        parent: None,
        editable: false,
        profiles: Vec::new(),
    }];
    for group in &config.groups {
        nodes.push(Node {
            key: group.id.clone(),
            name: group.name.clone(),
            parent: group.parent.clone(),
            editable: true,
            profiles: Vec::new(),
        });
    }
    for profile in &config.profiles {
        let key = group_key(config, profile.group.as_deref());
        if !nodes.iter().any(|node| node.key == key) {
            nodes.push(Node {
                name: key.trim_start_matches(NAMED).to_owned(),
                key: key.clone(),
                parent: None,
                editable: false,
                profiles: Vec::new(),
            });
        }
        let entry = (
            profile.id.clone(),
            profile.name.clone(),
            describe(profile),
            false,
        );
        if let Some(node) = nodes.iter_mut().find(|node| node.key == key) {
            node.profiles.push(entry);
        }
    }
    if !builtin.is_empty() {
        nodes.push(Node {
            key: BUILT_IN.to_owned(),
            name: tr("Built-in").to_owned(),
            parent: None,
            editable: false,
            profiles: builtin
                .iter()
                .map(|p| (p.id.clone(), p.name.clone(), p.command.clone(), true))
                .collect(),
        });
    }
    for node in &mut nodes {
        node.profiles.sort_by_key(|entry| entry.1.to_lowercase());
    }
    // Tabby: Ungrouped first, then by name, built-in and other fixed groups last.
    let rank = |node: &Node| -> (u8, String) {
        let order = if node.key == UNGROUPED {
            0
        } else if node.editable || node.key.starts_with(NAMED) {
            1
        } else {
            2
        };
        (order, node.name.to_lowercase())
    };
    nodes.sort_by_key(|node| rank(node));
    let keys: Vec<String> = nodes.iter().map(|node| node.key.clone()).collect();
    let is_root = |node: &Node| {
        node.parent
            .as_ref()
            .is_none_or(|parent| !keys.contains(parent) || parent == &node.key)
    };
    let mut rows = Vec::new();
    let mut visited = Vec::new();
    for index in 0..nodes.len() {
        if is_root(&nodes[index]) {
            push_group(&nodes, index, 0, collapsed, filter, &mut visited, &mut rows);
        }
    }
    // Groups only reachable through a parent loop are shown at the root.
    for index in 0..nodes.len() {
        if !visited.contains(&index) && in_parent_loop(&nodes, index) {
            push_group(&nodes, index, 0, collapsed, filter, &mut visited, &mut rows);
        }
    }
    rows
}

/// Whether following parents from this group comes back to a group already passed.
fn in_parent_loop(nodes: &[Node], start: usize) -> bool {
    let mut seen = vec![start];
    let mut current = start;
    while let Some(parent) = nodes[current].parent.as_ref() {
        let Some(next) = nodes.iter().position(|node| &node.key == parent) else {
            return false;
        };
        if seen.contains(&next) {
            return true;
        }
        seen.push(next);
        current = next;
    }
    false
}

fn push_group(
    nodes: &[Node],
    index: usize,
    depth: usize,
    collapsed: &[String],
    filter: &str,
    visited: &mut Vec<usize>,
    rows: &mut Vec<TreeRow>,
) {
    // A parent loop in a hand-edited config must not recurse forever.
    if visited.contains(&index) {
        return;
    }
    visited.push(index);
    let node = &nodes[index];
    let is_collapsed = collapsed.contains(&node.key);
    rows.push(TreeRow::Group {
        key: node.key.clone(),
        name: node.name.clone(),
        depth,
        collapsed: is_collapsed,
        editable: node.editable,
    });
    if is_collapsed {
        return;
    }
    for (id, name, description, builtin) in &node.profiles {
        if visible(name, description, filter) {
            rows.push(TreeRow::Profile {
                id: id.clone(),
                depth: depth + 1,
                builtin: *builtin,
            });
        }
    }
    for (child, candidate) in nodes.iter().enumerate() {
        if candidate.parent.as_deref() == Some(node.key.as_str()) && child != index {
            push_group(nodes, child, depth + 1, collapsed, filter, visited, rows);
        }
    }
}

/// Group ids a group may take as parent: not itself and none of its descendants.
pub(crate) fn parent_choices(config: &Config, group: &str) -> Vec<(String, String)> {
    let mut excluded = vec![group.to_owned()];
    loop {
        let more: Vec<String> = config
            .groups
            .iter()
            .filter(|g| {
                g.parent.as_ref().is_some_and(|p| excluded.contains(p)) && !excluded.contains(&g.id)
            })
            .map(|g| g.id.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        excluded.extend(more);
    }
    config
        .groups
        .iter()
        .filter(|g| !excluded.contains(&g.id))
        .map(|g| (g.id.clone(), g.name.clone()))
        .collect()
}

/// Deletes a group. Its child groups move to its parent; its profiles are deleted or become
/// ungrouped, as Tabby's second question decides.
pub(crate) fn delete_group(config: &mut Config, group: &str, delete_profiles: bool) {
    let parent = config
        .groups
        .iter()
        .find(|g| g.id == group)
        .and_then(|g| g.parent.clone());
    config.groups.retain(|g| g.id != group);
    for child in &mut config.groups {
        if child.parent.as_deref() == Some(group) {
            child.parent.clone_from(&parent);
        }
    }
    if delete_profiles {
        config
            .profiles
            .retain(|p| p.group.as_deref() != Some(group));
    } else {
        for profile in &mut config.profiles {
            if profile.group.as_deref() == Some(group) {
                profile.group = None;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use dt_config::{ProfileConfig, ProfileGroup};

    fn profile(id: &str, name: &str, group: Option<&str>) -> ProfileConfig {
        ProfileConfig {
            id: id.to_owned(),
            name: name.to_owned(),
            command: format!("/bin/{id}"),
            group: group.map(str::to_owned),
            ..ProfileConfig::default()
        }
    }

    fn group(id: &str, name: &str, parent: Option<&str>) -> ProfileGroup {
        ProfileGroup {
            id: id.to_owned(),
            name: name.to_owned(),
            parent: parent.map(str::to_owned),
            ..ProfileGroup::default()
        }
    }

    fn config() -> Config {
        Config {
            groups: vec![
                group("g-web", "Web", Some("g-srv")),
                group("g-srv", "Servers", None),
                group("g-lab", "Lab", None),
            ],
            profiles: vec![
                profile("b", "beta", Some("g-srv")),
                profile("a", "alpha", Some("g-srv")),
                profile("w", "www", Some("g-web")),
                profile("loose", "loose", None),
                profile("old", "old", Some("Legacy")),
            ],
            ..Config::default()
        }
    }

    fn names(rows: &[TreeRow]) -> Vec<String> {
        rows.iter()
            .map(|row| match row {
                TreeRow::Group { name, depth, .. } => format!("{}[{name}]", "-".repeat(*depth)),
                TreeRow::Profile { id, depth, .. } => format!("{}{id}", "-".repeat(*depth)),
            })
            .collect()
    }

    fn shells() -> Vec<BuiltinProfile> {
        vec![BuiltinProfile {
            id: "local:bash".to_owned(),
            name: "bash".to_owned(),
            command: "/bin/bash".to_owned(),
        }]
    }

    #[test]
    fn groups_follow_tabbys_order_and_nesting() {
        let rows = tree_rows(&config(), &shells(), &[], "");
        assert_eq!(
            names(&rows),
            [
                "[Ungrouped]",
                "-loose",
                "[Lab]",
                "[Legacy]",
                "-old",
                "[Servers]",
                "-a",
                "-b",
                "-[Web]",
                "--w",
                "[Built-in]",
                "-local:bash"
            ]
        );
        assert!(matches!(&rows[2], TreeRow::Group { editable: true, .. }));
        assert!(matches!(
            &rows[3],
            TreeRow::Group {
                editable: false,
                ..
            }
        ));
    }

    #[test]
    fn collapsed_groups_hide_their_content() {
        let rows = tree_rows(&config(), &[], &["g-srv".to_owned()], "");
        assert_eq!(
            names(&rows),
            [
                "[Ungrouped]",
                "-loose",
                "[Lab]",
                "[Legacy]",
                "-old",
                "[Servers]"
            ]
        );
    }

    #[test]
    fn filter_matches_name_and_description() {
        let rows = tree_rows(&config(), &shells(), &[], "BIN/W");
        let profiles: Vec<String> = names(&rows)
            .into_iter()
            .filter(|name| !name.contains('['))
            .collect();
        assert_eq!(profiles, ["--w"]);
    }

    #[test]
    fn parent_loops_do_not_hang() {
        let mut config = config();
        config.groups[1].parent = Some("g-web".to_owned());
        let rows = tree_rows(&config, &[], &[], "");
        let names = names(&rows);
        assert!(names.iter().any(|n| n.ends_with("[Servers]")), "{names:?}");
        assert!(names.iter().any(|n| n.ends_with("[Web]")), "{names:?}");
    }

    #[test]
    fn parent_choices_exclude_self_and_descendants() {
        let choices: Vec<String> = parent_choices(&config(), "g-srv")
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(choices, ["g-lab"]);
    }

    #[test]
    fn deleting_a_group_moves_or_deletes_its_profiles() {
        let mut kept = config();
        delete_group(&mut kept, "g-srv", false);
        assert!(kept.groups.iter().all(|g| g.id != "g-srv"));
        assert_eq!(
            kept.groups.iter().find(|g| g.id == "g-web").unwrap().parent,
            None
        );
        assert_eq!(
            kept.profiles.iter().filter(|p| p.group.is_none()).count(),
            3
        );
        let mut removed = config();
        delete_group(&mut removed, "g-srv", true);
        assert_eq!(removed.profiles.len(), 3);
    }
}
