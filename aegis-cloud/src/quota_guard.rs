//! In-flight AI request reservations. Daily quota is counted after a request completes, so without
//! a reservation many parallel requests could all pass the same "remaining > 0" check.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct QuotaReservations {
    inner: Arc<Mutex<HashMap<String, i64>>>,
}

/// Releases the reservation when dropped, on every exit path of the request handler.
pub struct QuotaReservation {
    owner: QuotaReservations,
    subject: String,
}

impl QuotaReservations {
    /// Reserves one request slot if completed usage plus in-flight requests is still below `limit`.
    pub fn try_reserve(&self, subject: &str, used_today: i64, limit: i64) -> Option<QuotaReservation> {
        let mut map = self.inner.lock().ok()?;
        let in_flight = map.get(subject).copied().unwrap_or(0);
        if used_today.saturating_add(in_flight) >= limit {
            return None;
        }
        map.insert(subject.to_string(), in_flight + 1);
        Some(QuotaReservation {
            owner: self.clone(),
            subject: subject.to_string(),
        })
    }

    #[cfg(test)]
    pub fn in_flight(&self, subject: &str) -> i64 {
        self.inner
            .lock()
            .map(|m| m.get(subject).copied().unwrap_or(0))
            .unwrap_or(0)
    }
}

impl Drop for QuotaReservation {
    fn drop(&mut self) {
        if let Ok(mut map) = self.owner.inner.lock() {
            if let Some(count) = map.get_mut(&self.subject) {
                *count -= 1;
                if *count <= 0 {
                    map.remove(&self.subject);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_requests_cannot_exceed_the_daily_limit() {
        let gate = QuotaReservations::default();
        let a = gate.try_reserve("anon:d1", 4, 5).expect("first fits");
        assert!(gate.try_reserve("anon:d1", 4, 5).is_none());
        assert!(gate.try_reserve("anon:d2", 4, 5).is_some());
        drop(a);
        assert_eq!(gate.in_flight("anon:d1"), 0);
        assert!(gate.try_reserve("anon:d1", 4, 5).is_some());
        assert!(gate.try_reserve("anon:d1", 5, 5).is_none());
    }
}
