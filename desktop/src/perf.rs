//! Development: frame timing. `CM_PERF=<file>` appends, once a second, how long frames took
//! (the time between two passes, which covers painting and the GPU) and what in a frame cost
//! the most (named spans). Off without the variable: a span is then one atomic load.

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

struct Stats {
    file: std::fs::File,
    last: Option<Instant>,
    since: Instant,
    gaps: Vec<f32>,
    spans: BTreeMap<&'static str, (f32, f32, u32)>,
}

fn stats() -> Option<&'static Mutex<Stats>> {
    static S: OnceLock<Option<Mutex<Stats>>> = OnceLock::new();
    S.get_or_init(|| {
        let path = std::env::var_os("CM_PERF")?;
        let file = std::fs::OpenOptions::new().create(true).append(true).open(path).ok()?;
        Some(Mutex::new(Stats { file, last: None, since: Instant::now(), gaps: vec![], spans: BTreeMap::new() }))
    })
    .as_ref()
}

/// Call once per pass of the main window.
pub fn frame(label: &str) {
    let Some(m) = stats() else { return };
    let mut s = m.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if let Some(last) = s.last {
        let gap = now - last;
        // A pause longer than this is the app idling, not a slow frame.
        if gap < Duration::from_millis(250) {
            s.gaps.push(gap.as_secs_f32() * 1000.0);
        }
    }
    s.last = Some(now);
    if now - s.since >= Duration::from_secs(1) {
        s.since = now;
        let mut g = std::mem::take(&mut s.gaps);
        let spans = std::mem::take(&mut s.spans);
        if g.is_empty() {
            return;
        }
        g.sort_by(f32::total_cmp);
        let avg = g.iter().sum::<f32>() / g.len() as f32;
        let p95 = g[(g.len() * 95 / 100).min(g.len() - 1)];
        let max = g[g.len() - 1];
        let slow = g.iter().filter(|x| **x > 20.0).count();
        let mut line = format!("[{label}] frames {} avg {avg:.1} p95 {p95:.1} max {max:.1} ms, >20ms: {slow}", g.len());
        for (name, (sum, mx, n)) in spans {
            line += &format!(" | {name} {:.2}/{mx:.2} ms x{n}", sum / n as f32);
        }
        let _ = writeln!(s.file, "{line}");
    }
}

/// Times its own life under `name` (average and worst per second).
pub struct Span(Option<(&'static str, Instant)>);

impl Span {
    pub fn new(name: &'static str) -> Self {
        Self(stats().map(|_| (name, Instant::now())))
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let (Some((name, at)), Some(m)) = (self.0, stats()) else { return };
        let ms = at.elapsed().as_secs_f32() * 1000.0;
        let mut s = m.lock().unwrap_or_else(|e| e.into_inner());
        let e = s.spans.entry(name).or_insert((0.0, 0.0, 0));
        e.0 += ms;
        e.1 = e.1.max(ms);
        e.2 += 1;
    }
}

/// The doodle's raster side in pixels (the last one seen), for the log.
pub fn note_side(side: usize) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SIDE: AtomicUsize = AtomicUsize::new(0);
    if stats().is_some() && SIDE.swap(side, Ordering::Relaxed) != side {
        if let Some(m) = stats() {
            let mut s = m.lock().unwrap_or_else(|e| e.into_inner());
            let _ = writeln!(s.file, "doodle side {side}px");
        }
    }
}
