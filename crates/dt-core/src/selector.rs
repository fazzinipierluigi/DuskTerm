//! The selector's filtering, as Tabby's `SelectorModalComponent.onFilterChange`: options sorted by
//! weight, group and name, or fuzzy matched on name, group and description, with free-input
//! options such as quick connect always offered last.

use std::cmp::Ordering;

/// One choice of the selector.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SelectorOption {
    pub id: String,
    pub name: String,
    pub group: Option<String>,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    /// Lower comes first.
    pub weight: i32,
    /// Shown instead of the name, with `%s` replaced by the typed text.
    pub free_input_pattern: Option<String>,
    /// Text Backspace puts in the input when this option is selected and the input is empty.
    pub free_input_equivalent: Option<String>,
}

/// How well `query` matches `text`: 1 exact, 2 prefix, 3 substring, 4 characters in order.
/// Both are compared in lowercase.
fn score(text: &str, query: &str) -> Option<u8> {
    let text = text.to_lowercase();
    if text == query {
        return Some(1);
    }
    if text.starts_with(query) {
        return Some(2);
    }
    if text.contains(query) {
        return Some(3);
    }
    let mut remaining = text.chars();
    query
        .chars()
        .all(|wanted| remaining.any(|c| c == wanted))
        .then_some(4)
}

fn best_score(option: &SelectorOption, query: &str) -> Option<u8> {
    [
        Some(option.name.as_str()),
        option.group.as_deref(),
        option.description.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter_map(|text| score(text, query))
    .min()
}

fn by_weight_group_name(a: &SelectorOption, b: &SelectorOption) -> Ordering {
    a.weight
        .cmp(&b.weight)
        .then_with(|| {
            a.group
                .as_deref()
                .unwrap_or("")
                .cmp(b.group.as_deref().unwrap_or(""))
        })
        .then_with(|| a.name.cmp(&b.name))
}

/// Indices of the options to show for `query`, in display order.
#[must_use]
pub fn filter(options: &[SelectorOption], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        let mut shown: Vec<usize> = (0..options.len())
            .filter(|&index| options[index].free_input_pattern.is_none())
            .collect();
        shown.sort_by(|&a, &b| by_weight_group_name(&options[a], &options[b]));
        return shown;
    }
    let mut matched: Vec<(u8, usize)> = options
        .iter()
        .enumerate()
        .filter_map(|(index, option)| best_score(option, &query).map(|score| (score, index)))
        .collect();
    // Stable, so equal scores keep the options' order.
    matched.sort_by_key(|&(score, _)| score);
    let mut shown: Vec<usize> = matched.into_iter().map(|(_, index)| index).collect();
    let mut free: Vec<usize> = (0..options.len())
        .filter(|&index| options[index].free_input_pattern.is_some() && !shown.contains(&index))
        .collect();
    free.sort_by_key(|&index| options[index].weight);
    shown.extend(free);
    shown
}

/// The text a row shows: the name, or the free-input pattern filled with the query.
#[must_use]
pub fn option_text(option: &SelectorOption, query: &str) -> String {
    option.free_input_pattern.as_ref().map_or_else(
        || option.name.clone(),
        |pattern| pattern.replace("%s", query),
    )
}
