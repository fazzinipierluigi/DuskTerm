//! A line diff between two texts, for showing a sync conflict.
//!
//! Longest common subsequence over lines, after trimming the common head and tail. Above
//! [`MAX_CELLS`] the changed middle is shown whole, first the local side then the remote one,
//! so a pathological remote cannot cost much time or memory.

/// One line of a diff.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DiffLine {
    /// The same on both sides.
    Same(String),
    /// Only on this device.
    Local(String),
    /// Only on the remote side.
    Remote(String),
}

/// Largest LCS table, in cells (2 bytes each).
pub const MAX_CELLS: usize = 1 << 20;

/// Compares `local` and `remote` line by line.
#[must_use]
pub fn line_diff(local: &str, remote: &str) -> Vec<DiffLine> {
    let a: Vec<&str> = local.lines().collect();
    let b: Vec<&str> = remote.lines().collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (mid_a, mid_b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut out = Vec::with_capacity(a.len() + b.len() - head - tail);
    out.extend(
        a[..head]
            .iter()
            .map(|line| DiffLine::Same((*line).to_owned())),
    );
    middle(mid_a, mid_b, &mut out);
    out.extend(
        a[a.len() - tail..]
            .iter()
            .map(|line| DiffLine::Same((*line).to_owned())),
    );
    out
}

fn middle(mine: &[&str], theirs: &[&str], out: &mut Vec<DiffLine>) {
    let (rows, cols) = (mine.len(), theirs.len());
    let too_big = rows
        .checked_add(1)
        .and_then(|height| height.checked_mul(cols + 1))
        .is_none_or(|cells| cells > MAX_CELLS);
    // u16 is enough: within the limit the shorter side has fewer than 1024 lines.
    if rows == 0 || cols == 0 || too_big {
        out.extend(mine.iter().map(|line| DiffLine::Local((*line).to_owned())));
        out.extend(
            theirs
                .iter()
                .map(|line| DiffLine::Remote((*line).to_owned())),
        );
        return;
    }
    // `table[row * width + col]` is the LCS length of `mine[row..]` and `theirs[col..]`.
    let width = cols + 1;
    let mut table = vec![0u16; (rows + 1) * width];
    for row in (0..rows).rev() {
        for col in (0..cols).rev() {
            table[row * width + col] = if mine[row] == theirs[col] {
                table[(row + 1) * width + col + 1] + 1
            } else {
                table[(row + 1) * width + col].max(table[row * width + col + 1])
            };
        }
    }
    let (mut row, mut col) = (0, 0);
    while row < rows && col < cols {
        if mine[row] == theirs[col] {
            out.push(DiffLine::Same(mine[row].to_owned()));
            row += 1;
            col += 1;
        } else if table[(row + 1) * width + col] >= table[row * width + col + 1] {
            out.push(DiffLine::Local(mine[row].to_owned()));
            row += 1;
        } else {
            out.push(DiffLine::Remote(theirs[col].to_owned()));
            col += 1;
        }
    }
    out.extend(
        mine[row..]
            .iter()
            .map(|line| DiffLine::Local((*line).to_owned())),
    );
    out.extend(
        theirs[col..]
            .iter()
            .map(|line| DiffLine::Remote((*line).to_owned())),
    );
}
