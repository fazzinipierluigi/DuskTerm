//! Interface translations.
#![allow(clippy::unwrap_used)]

use dt_core::i18n::{Language, parse_po, set_language, tr, tr_with};

#[test]
fn po_entries_with_continuations_and_escapes() {
    let po = "msgid \"\"\nmsgstr \"header\"\n\nmsgid \"Line \"\n\"one\"\nmsgstr \"Riga \\\"uno\\\"\"\n\nmsgctxt \"ctx\"\nmsgid \"Port\"\nmsgstr \"Porta\"\n\nmsgid \"Empty\"\nmsgstr \"\"\n";
    let catalog = parse_po(po);
    assert_eq!(
        catalog.get("Line one").map(String::as_str),
        Some("Riga \"uno\"")
    );
    assert!(!catalog.contains_key("Port"));
    assert!(!catalog.contains_key("Empty"));
    assert!(!catalog.contains_key(""));
}

#[test]
fn italian_uses_tabby_wording_and_falls_back_to_english() {
    set_language(Language::Italian);
    assert_eq!(tr("Abort all"), "Annulla tutto");
    assert_eq!(tr("Press the key now"), "Premi un tasto adesso");
    assert_eq!(
        tr("A string nobody translated"),
        "A string nobody translated"
    );
    assert_eq!(
        tr_with(
            "\"{command}\" is still running. Close?",
            &[("command", "vim")]
        ),
        "\"vim\" è ancora in esecuzione. Chiudere?"
    );
    set_language(Language::English);
    assert_eq!(tr("Abort all"), "Abort all");
}

#[test]
fn locale_codes() {
    assert_eq!(Language::from_code("it-IT"), Language::Italian);
    assert_eq!(Language::from_code("it_IT.UTF-8"), Language::Italian);
    assert_eq!(Language::from_code("en-US"), Language::English);
    assert_eq!(Language::resolve(Some("it-IT")), Language::Italian);
}

#[test]
fn every_duskterm_entry_is_translated() {
    let catalog = parse_po(include_str!("../i18n/duskterm-it-IT.po"));
    let ids = include_str!("../i18n/duskterm-it-IT.po")
        .matches("\nmsgid ")
        .count();
    assert_eq!(catalog.len(), ids);
}
