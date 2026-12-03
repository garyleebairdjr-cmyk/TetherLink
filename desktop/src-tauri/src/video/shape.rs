//! A software network shaper for tests: drops, delays and rate-limits the packets one call sends,
//! inside the app, so a bad network can be tried without sudo, `tc` or a second machine.
//!
//! Set from a test with `NetCfg::shape`, or, in a debug build only, from the environment:
//! `TETHERLINK_TEST_NET="loss=5,delay=40,kbps=500"` (percent, milliseconds one way, kbit/s).
//! A release build never reads that variable.
use std::{
    collections::VecDeque,
    net::SocketAddr,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    /// Share of packets dropped, 0.0 to 1.0.
    pub loss: f64,
    /// Added one-way delay.
    pub delay: Duration,
    /// Most bits per second sent; 0 for no cap. Like a router: packets wait in a queue of at most
    /// 200 ms; past that they are dropped.
    pub kbps: u32,
}

impl Shape {
    pub fn parse(s: &str) -> Option<Self> {
        let mut sh = Shape::default();
        for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (k, v) = part.split_once('=')?;
            let n: f64 = v.trim().parse().ok()?;
            match k.trim() {
                "loss" => sh.loss = (n / 100.0).clamp(0.0, 1.0),
                "delay" => sh.delay = Duration::from_millis(n.max(0.0) as u64),
                "kbps" => sh.kbps = n.max(0.0) as u32,
                _ => return None,
            }
        }
        Some(sh)
    }
    /// Debug builds only: `TETHERLINK_TEST_NET`.
    pub fn from_env() -> Option<Self> {
        if !cfg!(debug_assertions) { return None; }
        let v = std::env::var("TETHERLINK_TEST_NET").ok()?;
        let s = Self::parse(&v);
        match &s {
            Some(s) => eprintln!("video: TEST network shaping on: {:.0}% loss, {} ms delay, {} kbit/s cap", s.loss * 100.0, s.delay.as_millis(), s.kbps),
            None => eprintln!("video: TETHERLINK_TEST_NET not understood, ignored"),
        }
        s
    }
}

/// Packets on their way out through the shaper.
pub struct Shaper {
    shape: Shape,
    rng: u64,
    /// When the link is free again (rate cap).
    free_at: Instant,
    queue: VecDeque<(Instant, SocketAddr, Vec<u8>)>,
    pub dropped: u64,
}

impl Shaper {
    pub fn new(shape: Shape, seed: u64) -> Self {
        Self { shape, rng: seed | 1, free_at: Instant::now(), queue: VecDeque::new(), dropped: 0 }
    }
    fn chance(&mut self) -> f64 {
        // xorshift64: enough for dropping packets at a given rate, and repeatable.
        self.rng ^= self.rng << 13; self.rng ^= self.rng >> 7; self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Takes a packet to send; it comes back out of `due` when the shaped network delivers it.
    pub fn push(&mut self, now: Instant, to: SocketAddr, data: &[u8]) {
        if self.shape.loss > 0.0 && self.chance() < self.shape.loss { self.dropped += 1; return; }
        let mut at = now;
        if self.shape.kbps > 0 {
            let start = self.free_at.max(now);
            if start.duration_since(now) > Duration::from_millis(200) { self.dropped += 1; return; }
            let on_wire = Duration::from_secs_f64((data.len() as f64 + 28.0) * 8.0 / (self.shape.kbps as f64 * 1000.0));
            self.free_at = start + on_wire;
            at = self.free_at;
        }
        self.queue.push_back((at + self.shape.delay, to, data.to_vec()));
    }
    /// The packets whose time has come, in order.
    pub fn due(&mut self, now: Instant) -> Vec<(SocketAddr, Vec<u8>)> {
        let mut out = vec![];
        while self.queue.front().is_some_and(|(t, _, _)| *t <= now) {
            let (_, to, d) = self.queue.pop_front().unwrap();
            out.push((to, d));
        }
        out
    }
    pub fn next(&self) -> Option<Instant> { self.queue.front().map(|(t, _, _)| *t) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_drops_delays_and_caps_as_set() {
        assert_eq!(Shape::parse("loss=5, delay=40,kbps=500"), Some(Shape { loss: 0.05, delay: Duration::from_millis(40), kbps: 500 }));
        assert_eq!(Shape::parse("speed=3"), None);
        let to: SocketAddr = "192.0.2.1:9".parse().unwrap();
        let t0 = Instant::now();
        // 15% loss over 10 000 packets: within a point of it.
        let mut s = Shaper::new(Shape { loss: 0.15, ..Default::default() }, 7);
        for _ in 0..10_000 { s.push(t0, to, &[0; 100]); }
        assert!((1400..1600).contains(&s.dropped), "{}", s.dropped);
        // 40 ms later, not before.
        let mut s = Shaper::new(Shape { delay: Duration::from_millis(40), ..Default::default() }, 7);
        s.push(t0, to, &[1; 100]);
        assert!(s.due(t0 + Duration::from_millis(39)).is_empty());
        assert_eq!(s.due(t0 + Duration::from_millis(40)).len(), 1);
        // 500 kbit/s: 500 packets of 1000 bytes sent at once: the 200 ms queue holds about 13
        // (1028 bytes on the wire each: 16 ms), the rest are dropped.
        let mut s = Shaper::new(Shape { kbps: 500, ..Default::default() }, 7);
        for _ in 0..500 { s.push(t0, to, &[2; 1000]); }
        let through = s.due(t0 + Duration::from_secs(5)).len();
        assert!((12..=14).contains(&through), "{through} through, the queue holds 200 ms");
        assert_eq!(s.dropped as usize + through, 500);
    }
}
