//! Fixed-rate Minecraft world tick loop and TPS accounting.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::shared::SharedServer;

const TICK_INTERVAL: Duration = Duration::from_millis(50);
const REPORT_INTERVAL: Duration = Duration::from_secs(5);
const HISTORY_LEN: usize = 60;

/// Live tick counters for a single admitted world.
#[derive(Debug, Default)]
pub struct TickState {
    started: OnceLock<Instant>,
    total_ticks: AtomicU64,
    last_completed_ms: AtomicU64,
    history: Mutex<VecDeque<Report>>,
}

impl TickState {
    pub fn total_ticks(&self) -> u64 {
        self.total_ticks.load(Ordering::Acquire)
    }

    /// Rounded average since startup. The dashboard uses completed windows.
    pub fn tps(&self) -> u64 {
        let ticks = self.total_ticks();
        let millis = self.last_completed_ms.load(Ordering::Relaxed).max(1000);
        (ticks as f64 * 1000. / millis as f64).round() as u64
    }

    fn complete(&self, elapsed: Duration) {
        self.last_completed_ms
            .store(elapsed.as_millis() as u64, Ordering::Relaxed);
        self.total_ticks.fetch_add(1, Ordering::Release);
    }

    fn publish(&self, report: Report) {
        let mut history = self.history.lock().expect("tick history");
        if history.len() == HISTORY_LEN {
            history.pop_front();
        }
        history.push_back(report);
    }

    pub(crate) fn snapshot(&self) -> TickSnapshot {
        let history = self.history.lock().expect("tick history").clone();
        let total_ticks = self.total_ticks();
        let last = self.last_completed_ms.load(Ordering::Relaxed);
        let uptime_ms = self.started.get().map(|t| t.elapsed().as_millis() as u64);
        TickSnapshot {
            uptime_ms,
            total_ticks,
            last_tick_age_ms: uptime_ms
                .filter(|_| total_ticks > 0)
                .map(|t| t.saturating_sub(last)),
            history,
        }
    }
}

#[derive(serde::Serialize)]
pub(crate) struct TickSnapshot {
    pub(crate) uptime_ms: Option<u64>,
    total_ticks: u64,
    pub(crate) last_tick_age_ms: Option<u64>,
    history: VecDeque<Report>,
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
struct Report {
    end_ms: u64,
    elapsed_ms: f64,
    ticks: u64,
    tps: f64,
    avg_gameplay_ms: f64,
    max_gameplay_ms: f64,
}

/// The tick thread owns all partial measurements. Only a completed window
/// needs a lock, and HTTP serialization happens after releasing it.
#[derive(Default)]
struct Window {
    start: Duration,
    ticks: u64,
    work: Duration,
    longest: Duration,
}

impl Window {
    fn record(&mut self, end: Duration, work: Duration) -> Option<Report> {
        self.ticks += 1;
        self.work += work;
        self.longest = self.longest.max(work);
        let elapsed = end - self.start;
        if elapsed < REPORT_INTERVAL {
            return None;
        }
        let report = Report {
            end_ms: end.as_millis() as u64,
            elapsed_ms: elapsed.as_secs_f64() * 1000.,
            ticks: self.ticks,
            tps: self.ticks as f64 / elapsed.as_secs_f64(),
            avg_gameplay_ms: self.work.as_secs_f64() * 1000. / self.ticks as f64,
            max_gameplay_ms: self.longest.as_secs_f64() * 1000.,
        };
        *self = Self {
            start: end,
            ..Self::default()
        };
        Some(report)
    }
}

/// Start the server's 20 TPS loop. The returned counters remain valid thereafter.
pub fn start(server: SharedServer) -> Arc<TickState> {
    let (state, _worker) = spawn(server);
    state
}

/// Owned server worker: shutdown joins final dirty saves instead of detaching them.
pub struct TickWorker {
    server: SharedServer,
    state: Arc<TickState>,
    worker: Option<thread::JoinHandle<()>>,
}

impl TickWorker {
    pub fn state(&self) -> &Arc<TickState> {
        &self.state
    }
}

impl Drop for TickWorker {
    fn drop(&mut self) {
        self.server.request_shutdown();
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                eprintln!("[bcore] tick worker panicked during shutdown");
            }
        }
    }
}

pub(crate) fn start_owned(server: SharedServer) -> TickWorker {
    let (state, worker) = spawn(Arc::clone(&server));
    TickWorker {
        server,
        state,
        worker: Some(worker),
    }
}

fn spawn(server: SharedServer) -> (Arc<TickState>, thread::JoinHandle<()>) {
    let state = Arc::clone(&server.ticks);
    let counters = Arc::clone(&state);
    let worker = thread::Builder::new()
        .name("bcore-tick".into())
        .spawn(move || run(server, counters))
        .expect("spawn tick thread");
    (state, worker)
}

struct TickExit<'a>(&'a crate::shared::ServerState);

impl Drop for TickExit<'_> {
    fn drop(&mut self) {
        self.0.request_shutdown();
        self.0.blocks.cancel_pending();
    }
}

fn run(server: SharedServer, state: Arc<TickState>) {
    let _exit = TickExit(&server);
    let mut blocks = match crate::blocks::BlockOwner::new(&server) {
        Ok(owner) => owner,
        Err(error) => {
            eprintln!("[bcore] gameplay owner admission failed: {error}");
            return;
        }
    };
    let started = Instant::now();
    state
        .started
        .set(started)
        .expect("one tick loop per server");
    let mut next_tick = started + TICK_INTERVAL;
    let mut window = Window::default();
    while !server.is_shutting_down() {
        let now = Instant::now();
        if now < next_tick {
            thread::sleep(next_tick - now);
        }
        if server.is_shutting_down() {
            break;
        }
        server.tick_clock();
        let work_started = Instant::now();
        if let Err(error) = blocks.tick(&server) {
            eprintln!("[bcore] gameplay dirty save failed: {error}");
            break;
        }
        let finished = Instant::now();
        let elapsed = finished - started;
        state.complete(elapsed);
        next_tick += TICK_INTERVAL;
        if next_tick < finished {
            next_tick = finished + TICK_INTERVAL;
        }
        if let Some(report) = window.record(elapsed, finished - work_started) {
            state.publish(report);
            println!(
                "[bcore] TPS: {:.1} ({} ticks), max gameplay work {:.2} ms",
                report.tps, report.ticks, report.max_gameplay_ms
            );
        }
    }
    if let Err(error) = blocks.finish(&server) {
        eprintln!("[bcore] final gameplay dirty save failed: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counters_start_at_zero() {
        let state = TickState::default();
        assert_eq!(state.total_ticks(), 0);
        assert_eq!(state.tps(), 0);
        let snapshot = state.snapshot();
        assert!(snapshot.uptime_ms.is_none() && snapshot.last_tick_age_ms.is_none());
        assert!(snapshot.history.is_empty());
    }

    #[test]
    fn reports_use_real_elapsed_time_and_reset_peak_and_mean_together() {
        let mut window = Window::default();
        for n in 1..100 {
            assert!(window
                .record(Duration::from_millis(n * 50), Duration::from_millis(1))
                .is_none());
        }
        let report = window
            .record(Duration::from_millis(6250), Duration::from_millis(101))
            .unwrap();
        assert_eq!(
            (report.ticks, report.tps, report.elapsed_ms),
            (100, 16., 6250.)
        );
        assert_eq!((report.avg_gameplay_ms, report.max_gameplay_ms), (2., 101.));
        let next = window
            .record(Duration::from_millis(11250), Duration::ZERO)
            .unwrap();
        assert_eq!(
            (
                next.ticks,
                next.tps,
                next.avg_gameplay_ms,
                next.max_gameplay_ms
            ),
            (1, 0.2, 0., 0.)
        );
    }

    #[test]
    fn the_tick_worker_and_status_share_one_bounded_history_per_server() {
        let server = crate::shared::new_shared_server_26_3();
        let mut window = Window::default();
        for n in 1..=HISTORY_LEN + 2 {
            let elapsed = REPORT_INTERVAL * n as u32;
            server
                .ticks
                .publish(window.record(elapsed, Duration::ZERO).unwrap());
        }
        let history = server.ticks.snapshot().history;
        assert_eq!(history.len(), HISTORY_LEN);
        assert_eq!(history.front().unwrap().end_ms, 15_000);
        assert_eq!(history.back().unwrap().end_ms, 310_000);
        let other = crate::shared::new_shared_server();
        let worker = start_owned(Arc::clone(&other));
        assert!(Arc::ptr_eq(worker.state(), &other.ticks));
        assert!(other.ticks.snapshot().history.is_empty());
        drop(worker);
        assert!(other.is_shutting_down());
    }
}
