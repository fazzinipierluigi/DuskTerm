//! Fuzzy ranking.

use dt_ui::fuzzy::{fuzzy_rank, fuzzy_score};

#[test]
fn fuzzy_prefers_word_starts() {
    let items = [
        "Reset zoom",
        "Split right",
        "Show command selector",
        "Close pane",
    ];
    assert_eq!(fuzzy_rank("sr", &items)[0], 1);
    assert_eq!(fuzzy_rank("csel", &items)[0], 2);
}

#[test]
fn fuzzy_requires_all_characters_in_order() {
    assert!(fuzzy_score("zx", "zoom").is_none());
    assert!(fuzzy_score("mo", "om").is_none());
    assert!(fuzzy_score("ZOOM", "reset zoom").is_some());
}

#[test]
fn empty_query_keeps_order() {
    assert_eq!(fuzzy_rank("", &["b", "a"]), [0, 1]);
}

#[test]
fn handles_non_ascii_text() {
    assert!(fuzzy_score("è", "Perché è così").is_some());
}
