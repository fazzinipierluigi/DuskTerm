//! Deterministic 200-column scrollback fixtures.

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }
}

/// Log-like lines that repeat most of their content.
#[must_use]
pub fn repetitive(lines: usize, cols: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(lines * (cols + 2));
    for n in 0..lines {
        let mut line = format!("2026-11-23T12:00:00Z INFO request id={n:08} status=200 path=/api/v1/items ");
        while line.len() < cols {
            line.push_str("ok ");
        }
        line.truncate(cols);
        out.extend_from_slice(line.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out
}

/// Varied printable ASCII with frequent SGR color changes.
#[must_use]
pub fn varied_styled(lines: usize, cols: usize) -> Vec<u8> {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut out = Vec::with_capacity(lines * (cols * 2));
    for _ in 0..lines {
        let mut used = 0;
        while used < cols {
            let color = 30 + rng.below(8);
            let bold = rng.below(2);
            out.extend_from_slice(format!("\x1b[{bold};{color}m").as_bytes());
            let run = (4 + rng.below(16) as usize).min(cols - used);
            for _ in 0..run {
                out.push(33 + rng.below(94) as u8);
            }
            used += run;
        }
        out.extend_from_slice(b"\x1b[0m\r\n");
    }
    out
}

/// Mixed ASCII, accented, combining, CJK and emoji text.
#[must_use]
pub fn mixed_unicode(lines: usize, cols: usize) -> Vec<u8> {
    const NARROW: &[char] = &['a', 'é', 'ñ', 'ß', 'ж', 'λ', '→', '█'];
    const WIDE: &[char] = &['界', '語', '日', '本', '🦝', '🌆', '한', '字'];
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    let mut out = String::with_capacity(lines * cols * 2);
    for _ in 0..lines {
        let mut used = 0;
        while used < cols {
            match rng.below(10) {
                0..=2 if used + 2 <= cols => {
                    out.push(WIDE[rng.below(WIDE.len() as u64) as usize]);
                    used += 2;
                }
                3 => {
                    out.push('e');
                    out.push('\u{301}');
                    used += 1;
                }
                4..=6 => {
                    out.push(NARROW[rng.below(NARROW.len() as u64) as usize]);
                    used += 1;
                }
                _ => {
                    out.push(char::from(33 + rng.below(94) as u8));
                    used += 1;
                }
            }
        }
        out.push_str("\r\n");
    }
    out.into_bytes()
}
