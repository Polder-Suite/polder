//! Limits how often someone can guess. Kept in memory, so a restart forgets it.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

pub const TRIES: u32 = 10;
pub const WINDOW: Duration = Duration::from_secs(15 * 60);
const MOST_KEYS: usize = 10_000;

struct Count {
    since: Instant,
    tries: u32,
}

/// Counts tries per key. Use a hash as the key, so that its size is fixed.
#[derive(Default)]
pub struct Limiter(Mutex<HashMap<Vec<u8>, Count>>);

impl Limiter {
    /// Counts a try. Returns how long to wait when there were too many.
    pub fn try_now(&self, key: &[u8], now: Instant) -> Result<(), Duration> {
        let mut counts = self.counts();
        if counts.len() >= MOST_KEYS && !counts.contains_key(key) {
            counts.retain(|_, count| now.duration_since(count.since) < WINDOW);
            // Forgetting the oldest is safer than refusing people we have not seen.
            if counts.len() >= MOST_KEYS {
                let oldest = counts.iter().min_by_key(|(_, count)| count.since);
                if let Some(key) = oldest.map(|(key, _)| key.clone()) {
                    counts.remove(&key);
                }
            }
        }
        let count = counts.entry(key.to_vec()).or_insert(Count {
            since: now,
            tries: 0,
        });
        let passed = now.duration_since(count.since);
        if passed >= WINDOW {
            *count = Count {
                since: now,
                tries: 0,
            };
        } else if count.tries >= TRIES {
            // A refused try does not make the wait longer.
            return Err(WINDOW - passed);
        }
        count.tries += 1;
        Ok(())
    }

    /// A try that turned out to be right does not count.
    pub fn give_back(&self, key: &[u8]) {
        if let Some(count) = self.counts().get_mut(key) {
            count.tries = count.tries.saturating_sub(1);
        }
    }

    fn counts(&self) -> MutexGuard<'_, HashMap<Vec<u8>, Count>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_after_too_many_tries_and_starts_again_later() {
        let limiter = Limiter::default();
        let start = Instant::now();
        for _ in 0..TRIES {
            assert_eq!(limiter.try_now(b"noor", start), Ok(()));
        }
        let later = start + Duration::from_secs(60);
        for _ in 0..3 {
            let wait = limiter.try_now(b"noor", later);
            assert_eq!(wait, Err(WINDOW - Duration::from_secs(60)));
        }
        assert_eq!(limiter.try_now(b"eva", later), Ok(()));
        assert_eq!(limiter.try_now(b"noor", start + WINDOW), Ok(()));
    }

    #[test]
    fn a_right_try_does_not_count() {
        let limiter = Limiter::default();
        let now = Instant::now();
        for _ in 0..3 * TRIES {
            assert_eq!(limiter.try_now(b"noor", now), Ok(()));
            limiter.give_back(b"noor");
        }
    }

    #[test]
    fn does_not_grow_without_end() {
        let limiter = Limiter::default();
        let start = Instant::now();
        for number in 0..MOST_KEYS + 5 {
            let now = start + Duration::from_micros(number as u64);
            assert_eq!(limiter.try_now(&number.to_be_bytes(), now), Ok(()));
        }
        assert_eq!(limiter.counts().len(), MOST_KEYS);
        limiter.try_now(b"new", start + 2 * WINDOW).unwrap();
        assert_eq!(limiter.counts().len(), 1);
    }
}
