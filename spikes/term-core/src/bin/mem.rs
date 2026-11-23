//! Measures full-history heap use against stock `alacritty_terminal`.

use alacritty_terminal::event::VoidListener;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::Processor;
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;
use term_core::{Terminal, fixtures};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size(), Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        LIVE.fetch_add(new_size, Relaxed);
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const LINES: usize = 10_000;
const COLS: usize = 200;
const MIB: f64 = 1024.0 * 1024.0;

fn compact(data: &[u8]) -> serde_json::Value {
    let base = LIVE.load(Relaxed);
    let start = Instant::now();
    let mut term = Terminal::new(COLS as u16, 24, LINES);
    term.feed(data);
    term.feed(&b"\r\n".repeat(24));
    let elapsed = start.elapsed().as_secs_f64();
    let live = LIVE.load(Relaxed) - base;
    json!({"history_lines": term.history_len(), "heap_mib": live as f64 / MIB,
        "history_mib": term.history_heap_bytes() as f64 / MIB,
        "throughput_mib_s": data.len() as f64 / MIB / elapsed})
}

fn stock(data: &[u8]) -> serde_json::Value {
    let base = LIVE.load(Relaxed);
    let start = Instant::now();
    let config = Config { scrolling_history: LINES, ..Config::default() };
    let mut term = Term::new(config, &TermSize::new(COLS, 24), VoidListener);
    let mut parser: Processor = Processor::new();
    parser.advance(&mut term, data);
    parser.advance(&mut term, &b"\r\n".repeat(24));
    let elapsed = start.elapsed().as_secs_f64();
    let live = LIVE.load(Relaxed) - base;
    json!({"heap_mib": live as f64 / MIB, "throughput_mib_s": data.len() as f64 / MIB / elapsed})
}

fn main() {
    let cases = [
        ("repetitive", fixtures::repetitive(LINES + 24, COLS)),
        ("varied_styled", fixtures::varied_styled(LINES + 24, COLS)),
        ("mixed_unicode", fixtures::mixed_unicode(LINES + 24, COLS)),
    ];
    let mut report = serde_json::Map::new();
    for (name, data) in &cases {
        report.insert((*name).into(), json!({"input_mib": data.len() as f64 / MIB,
            "compact": compact(data), "alacritty_terminal_0_26": stock(data)}));
    }
    println!("{}", serde_json::to_string_pretty(&json!({
        "evidence": "measured", "scene": "10k x 200, allocator live bytes",
        "budget_mib_per_tab": 6, "judged_fixture": "varied_styled", "fixtures": report
    })).expect("report serializes"));
}
