//! Link detection.
#![allow(clippy::expect_used, clippy::similar_names, clippy::assert_is_empty)]

use dt_mod_linkifier::{Target, find_links, link_at};

#[test]
fn urls_ips_and_paths() {
    let line = "see https://example.org/a?b=1, 192.168.1.20 and ~/notes/todo.md;";
    let links = find_links(line);
    let targets: Vec<&Target> = links.iter().map(|link| &link.target).collect();
    assert_eq!(
        targets,
        [
            &Target::Url("https://example.org/a?b=1".to_owned()),
            &Target::Ip("192.168.1.20".to_owned()),
            &Target::File("~/notes/todo.md".to_owned()),
        ]
    );
}

#[test]
fn column_lookup_uses_characters() {
    let line = "è → https://dusk.test/x";
    let link = link_at(line, 6).expect("a link at column 6");
    assert_eq!(link.target, Target::Url("https://dusk.test/x".to_owned()));
    assert_eq!(link.start, 4);
    assert!(link_at(line, 1).is_none());
}

#[test]
fn plain_words_are_not_links() {
    assert!(find_links("hello world: nothing to open here").is_empty());
    assert_eq!(
        find_links("www.rust-lang.org")[0].target,
        Target::Url("https://www.rust-lang.org".to_owned())
    );
}

#[test]
fn windows_paths() {
    assert_eq!(
        find_links(r"open C:\Users\me\file.txt now")[0].target,
        Target::File(r"C:\Users\me\file.txt".to_owned())
    );
}
