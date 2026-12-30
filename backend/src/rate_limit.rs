//! Bounded in-memory sliding-window rate limiter with automatic TTL cleanup.
//!
//! Protects against brute-force logins (keyed by both email and client IP) and
//! upload abuse without unbounded memory growth.
//! NOTE: For multi-instance horizontal scaling, pair this with a shared Redis/DB
//! limiter or reverse-proxy rate limiting (documented in README.md).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct RateLimiter {
    inner: Arc<Mutex<HashMap<String, (u32, Instant)>>>,
    max_attempts: u32,
    window: Duration,
    max_entries: usize,
}

impl RateLimiter {
    pub fn new(max_attempts: u32, window: Duration, max_entries: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            max_attempts,
            window,
            max_entries: max_entries.max(64),
        }
    }

    fn prune(map: &mut HashMap<String, (u32, Instant)>, window: Duration, max_entries: usize) {
        let now = Instant::now();
        map.retain(|_, (_, since)| now.duration_since(*since) < window);
        if map.len() > max_entries {
            // Evict oldest entries first so memory stays strictly bounded.
            let mut entries: Vec<(String, Instant)> =
                map.iter().map(|(k, (_, t))| (k.clone(), *t)).collect();
            entries.sort_by_key(|(_, t)| *t);
            let remove_n = map.len() - max_entries;
            for (k, _) in entries.into_iter().take(remove_n) {
                map.remove(&k);
            }
        }
    }

    /// Returns `true` if the key is currently blocked (exceeded limit within window).
    pub fn is_limited(&self, key: &str) -> bool {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((count, since)) = map.get(key).copied() {
            if since.elapsed() >= self.window {
                map.remove(key);
                return false;
            }
            return count >= self.max_attempts;
        }
        false
    }

    /// Records a hit for `key` and returns `true` if the request is allowed,
    /// `false` if it has exceeded the limit.
    pub fn check_and_hit(&self, key: &str) -> bool {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= self.max_entries {
            Self::prune(&mut map, self.window, self.max_entries - 1);
        }
        let now = Instant::now();
        match map.get_mut(key) {
            Some((count, since)) => {
                if now.duration_since(*since) >= self.window {
                    *count = 1;
                    *since = now;
                    true
                } else if *count >= self.max_attempts {
                    false
                } else {
                    *count += 1;
                    true
                }
            }
            None => {
                map.insert(key.to_string(), (1, now));
                true
            }
        }
    }

    /// Increments the failure count for `key` without rejecting.
    pub fn record_failure(&self, key: &str) {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= self.max_entries {
            Self::prune(&mut map, self.window, self.max_entries - 1);
        }
        let now = Instant::now();
        let entry = map.entry(key.to_string()).or_insert((0, now));
        if now.duration_since(entry.1) >= self.window {
            *entry = (1, now);
        } else {
            entry.0 = entry.0.saturating_add(1);
        }
    }

    /// Clears tracking for `key` (e.g. after a successful login).
    pub fn reset(&self, key: &str) {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(key);
    }

    /// Periodically called to free expired buckets.
    pub fn cleanup(&self) {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Self::prune(&mut map, self.window, self.max_entries);
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_and_resets() {
        let rl = RateLimiter::new(3, Duration::from_secs(60), 100);
        assert!(rl.check_and_hit("k1"));
        assert!(rl.check_and_hit("k1"));
        assert!(rl.check_and_hit("k1"));
        assert!(!rl.check_and_hit("k1"));
        assert!(rl.is_limited("k1"));
        rl.reset("k1");
        assert!(!rl.is_limited("k1"));
        assert!(rl.check_and_hit("k1"));
    }

    #[test]
    fn enforces_max_entries_cap() {
        let rl = RateLimiter::new(5, Duration::from_secs(60), 64);
        for i in 0..200 {
            rl.record_failure(&format!("ip-{i}"));
        }
        assert!(rl.len() <= 64);
    }
}
