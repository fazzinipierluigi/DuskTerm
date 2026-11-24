//! Filtering of the selector, as Tabby's `SelectorModalComponent.onFilterChange`.

#![allow(clippy::assert_is_empty)]

use dt_core::selector::{SelectorOption, filter, option_text};

fn option(id: &str, name: &str, group: Option<&str>, weight: i32) -> SelectorOption {
    SelectorOption {
        id: id.to_owned(),
        name: name.to_owned(),
        group: group.map(str::to_owned),
        weight,
        ..SelectorOption::default()
    }
}

fn free(id: &str, weight: i32) -> SelectorOption {
    SelectorOption {
        id: id.to_owned(),
        name: "Quick connect".to_owned(),
        free_input_pattern: Some("Connect to \"%s\"...".to_owned()),
        weight,
        ..SelectorOption::default()
    }
}

fn ids(options: &[SelectorOption], query: &str) -> Vec<String> {
    filter(options, query)
        .into_iter()
        .map(|index| options[index].id.clone())
        .collect()
}

#[test]
fn empty_query_sorts_by_weight_group_name_and_hides_free_input() {
    let options = vec![
        option("manage", "Manage profiles", None, 10),
        option("b", "beta", Some("Servers"), 1),
        free("quick", 0),
        option("a", "alpha", Some("Servers"), 1),
        option("z", "zsh", Some("Built-in"), 2),
        option("c", "gamma", Some("Lab"), 1),
        option("recent", "beta", Some("Recent"), -3),
    ];
    assert_eq!(
        ids(&options, "  "),
        ["recent", "c", "a", "b", "z", "manage"]
    );
}

#[test]
fn query_matches_in_order_and_ranks_exact_first() {
    let mut subsequence = option("sub", "prod-db-1", None, 0);
    subsequence.description = Some("db.example".to_owned());
    let options = vec![
        subsequence,
        option("contains", "my-prod", None, 0),
        option("prefix", "production", None, 0),
        option("exact", "PROD", None, 0),
        option("none", "staging", None, 0),
        option("group", "web", Some("Prod servers"), 0),
    ];
    assert_eq!(
        ids(&options, "prod"),
        ["exact", "sub", "prefix", "group", "contains"]
    );
    // Characters in order but not contiguous still match.
    assert_eq!(ids(&options, "pdb1"), ["sub"]);
    // The description is searched too.
    assert_eq!(ids(&options, "example"), ["sub"]);
}

#[test]
fn free_input_options_always_follow_matches() {
    let options = vec![
        free("quick-telnet", 1),
        option("a", "host-a", None, 1),
        free("quick-ssh", 0),
    ];
    assert_eq!(ids(&options, "host"), ["a", "quick-ssh", "quick-telnet"]);
    // A free-input option matched by its own name is not listed twice.
    assert_eq!(ids(&options, "quick"), ["quick-telnet", "quick-ssh"]);
}

#[test]
fn no_match_leaves_only_free_input() {
    let options = vec![option("a", "alpha", None, 0), free("quick", 0)];
    assert_eq!(ids(&options, "zzz"), ["quick"]);
    assert!(filter(&[option("a", "alpha", None, 0)], "zzz").is_empty());
}

#[test]
fn option_text_fills_the_pattern() {
    let quick = free("quick", 0);
    assert_eq!(
        option_text(&quick, "root@host"),
        "Connect to \"root@host\"..."
    );
    assert_eq!(option_text(&option("a", "alpha", None, 0), "x"), "alpha");
}
