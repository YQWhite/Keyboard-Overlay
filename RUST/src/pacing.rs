use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

static OUTPUT_LIMIT: AtomicU32 = AtomicU32::new(60);
pub fn set_limit(limit: u32) {
    OUTPUT_LIMIT.store(limit, Ordering::Relaxed);
}
pub fn limit() -> u32 {
    OUTPUT_LIMIT.load(Ordering::Relaxed)
}

pub struct FrameGate {
    rate: u32,
    next: Instant,
}
impl FrameGate {
    pub fn new() -> Self {
        Self {
            rate: u32::MAX,
            next: Instant::now(),
        }
    }
    pub fn admit(&mut self, now: Instant, rate: u32) -> bool {
        if rate != self.rate {
            self.rate = rate;
            self.next = now;
        }
        if rate == 0 {
            return true;
        }
        let interval = Duration::from_secs_f64(1.0 / rate as f64);
        // Small timer jitter must not turn 60 Hz into 30 Hz. Keep phase across
        // frames and allow <= 1 ms leeway, without accumulating faster draws.
        let slack = (interval / 10).min(Duration::from_millis(1));
        if now + slack < self.next {
            return false;
        }
        self.next = next_deadline(self.next, now, interval);
        true
    }
}

/// Advance from the previous target, not the end of the last frame. Missed
/// deadlines skip forward; they never produce a catch-up burst or a busy loop.
pub fn next_deadline(previous: Instant, now: Instant, interval: Duration) -> Instant {
    let next = previous + interval;
    if next > now { next } else { now + interval }
}

#[derive(Default)]
struct Samples {
    recent: VecDeque<Instant>,
    trace: Vec<f64>,
}
pub struct FrameMeter {
    start: Instant,
    trace: bool,
    samples: Mutex<Samples>,
}
impl FrameMeter {
    pub fn new(start: Instant) -> Arc<Self> {
        Arc::new(Self {
            start,
            trace: std::env::var_os("KEYLOOM_FRAME_REPORT").is_some(),
            samples: Mutex::default(),
        })
    }
    /// A GL paint callback runs after egui tessellation, on the rendered output.
    /// Count actual GPU paint passes, rather than requested WM_PAINT messages.
    pub fn paint(self: &Arc<Self>, ui: &egui::Ui) {
        let meter = self.clone();
        ui.painter().add(egui::PaintCallback {
            rect: ui.max_rect(),
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(move |_, _| {
                meter.record()
            })),
        });
    }
    fn record(&self) {
        let now = Instant::now();
        let mut samples = self.samples.lock().unwrap();
        samples.recent.push_back(now);
        while samples
            .recent
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1))
        {
            samples.recent.pop_front();
        }
        if self.trace {
            samples
                .trace
                .push(now.duration_since(self.start).as_secs_f64());
        }
    }
    pub fn fps(&self) -> f64 {
        let samples = self.samples.lock().unwrap();
        match (samples.recent.front(), samples.recent.back()) {
            (Some(first), Some(last))
                if last > first && last.elapsed() < Duration::from_secs(1) =>
            {
                (samples.recent.len() - 1) as f64 / last.duration_since(*first).as_secs_f64()
            }
            _ => 0.0,
        }
    }
    pub fn trace(&self) -> Vec<f64> {
        self.samples.lock().unwrap().trace.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Config;
    #[test]
    fn old_configs_default_to_60_and_new_configs_preserve_high_refresh_and_unlimited() {
        let mut config: Config = serde_json::from_str(r#"{"output":{"fps":60}}"#).unwrap();
        assert!(!config.output.unlimited_fps);
        assert_eq!(config.output.frame_limit(240), 60);
        config.output.fps = 360;
        config.validate().unwrap();
        assert_eq!(config.output.frame_limit(240), 240);
        assert_eq!(config.output.frame_limit(480), 360);
        config.output.unlimited_fps = true;
        assert_eq!(config.output.frame_limit(60), 0);
        let loaded: Config =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert!(loaded.output.unlimited_fps);
        assert_eq!(loaded.output.fps, 360);
    }
    #[test]
    fn deadlines_do_not_add_render_time_or_generate_catch_up_bursts() {
        let start = Instant::now();
        let period = Duration::from_nanos(16_666_667);
        assert_eq!(
            next_deadline(start, start + Duration::from_millis(4), period),
            start + period
        );
        let late = start + Duration::from_millis(80);
        assert_eq!(next_deadline(start, late, period), late + period);
    }
    #[test]
    fn animation_repaint_bursts_are_capped_without_halving_jittery_timer_frames() {
        let start = Instant::now();
        let mut gate = FrameGate::new();
        let admitted = (0..3000)
            .filter(|ms| gate.admit(start + Duration::from_millis(*ms), 60))
            .count();
        assert!((179..=181).contains(&admitted), "{admitted}");
        let mut gate = FrameGate::new();
        for frame in 0..180 {
            let jitter = if frame % 2 == 0 { 0.0 } else { 0.0004 };
            assert!(gate.admit(
                start + Duration::from_secs_f64(frame as f64 / 60.0 + jitter),
                60
            ));
        }
        assert!(gate.admit(start, 30)); // Changing settings takes effect immediately.
        for _ in 0..100 {
            assert!(gate.admit(start, 0));
        }
    }
}
