//! Fuzzy matching for the command palette and profile selector.

const MATCH: i32 = 10;
const WORD_START: i32 = 24;
const CONSECUTIVE: i32 = 16;
const GAP: i32 = 1;

fn is_word_start(text: &[char], index: usize) -> bool {
    index == 0
        || text
            .get(index - 1)
            .is_some_and(|previous| !previous.is_alphanumeric())
}

fn folded(text: &str) -> Vec<char> {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// Scores `text` against `query`. Returns `None` unless all query characters appear in order.
#[must_use]
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let query = folded(query);
    let text = folded(text);
    if query.is_empty() {
        return Some(0);
    }
    // Best score of a match ending exactly at each text position.
    let mut previous: Vec<Option<i32>> = vec![None; text.len()];
    for (depth, wanted) in query.iter().enumerate() {
        let mut current = vec![None; text.len()];
        let mut best_before: Option<i32> = None;
        for (index, character) in text.iter().enumerate() {
            if character == wanted {
                let base = MATCH
                    + if is_word_start(&text, index) {
                        WORD_START
                    } else {
                        0
                    };
                let joined = (index > 0)
                    .then(|| previous[index - 1])
                    .flatten()
                    .map(|score| score + CONSECUTIVE);
                let chained = if depth == 0 {
                    Some(0)
                } else {
                    best_before.max(joined)
                };
                current[index] = chained.map(|score| score + base);
            }
            if let Some(score) = previous[index] {
                best_before = Some(best_before.map_or(score, |best| best.max(score)) - GAP);
            } else {
                best_before = best_before.map(|best| best - GAP);
            }
        }
        previous = current;
    }
    previous.into_iter().flatten().max()
}

/// Returns matching item indices, best first. Ties keep their original order.
#[must_use]
pub fn fuzzy_rank<S: AsRef<str>>(query: &str, items: &[S]) -> Vec<usize> {
    let mut ranked: Vec<(usize, i32)> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| fuzzy_score(query, item.as_ref()).map(|score| (index, score)))
        .collect();
    ranked.sort_by_key(|&(index, score)| (std::cmp::Reverse(score), index));
    ranked.into_iter().map(|(index, _)| index).collect()
}
