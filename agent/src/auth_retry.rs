//! Shared authentication cooldown. A revoked credential never becomes a local grant.
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};
#[derive(Default)]
pub struct AuthRetry(Mutex<State>);
#[derive(Default)]
struct State {
    until: Option<Instant>,
    failures: u32,
}
impl AuthRetry {
    pub fn remaining(&self) -> Duration {
        self.remaining_at(Instant::now())
    }
    fn remaining_at(&self, now: Instant) -> Duration {
        self.0
            .lock()
            .unwrap()
            .until
            .map_or(Duration::ZERO, |t| t.saturating_duration_since(now))
    }
    pub fn reject(&self) {
        self.reject_at(Instant::now());
    }
    fn reject_at(&self, now: Instant) {
        let mut s = self.0.lock().unwrap();
        // Simultaneous failures from three lanes are one failed probe, not three.
        if s.until.is_some_and(|t| t > now) {
            return;
        }
        let seconds = (60u64 << s.failures.min(3)).min(300);
        s.failures = s.failures.saturating_add(1);
        s.until = Some(now + Duration::from_secs(seconds));
    }
    pub fn authenticated_configuration(&self) {
        *self.0.lock().unwrap() = State::default();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_failures_are_bounded_and_only_verified_configuration_resets() {
        let a = AuthRetry::default();
        let t = Instant::now();
        a.reject_at(t);
        a.reject_at(t + Duration::from_secs(1));
        assert_eq!(a.remaining_at(t), Duration::from_secs(60));
        assert_eq!(a.remaining_at(t + Duration::from_secs(61)), Duration::ZERO);
        a.reject_at(t + Duration::from_secs(61));
        assert_eq!(
            a.remaining_at(t + Duration::from_secs(61)),
            Duration::from_secs(120)
        );
        a.reject_at(t + Duration::from_secs(182));
        a.reject_at(t + Duration::from_secs(423));
        assert_eq!(
            a.remaining_at(t + Duration::from_secs(423)),
            Duration::from_secs(300)
        );
        a.authenticated_configuration();
        assert_eq!(a.remaining_at(t), Duration::ZERO);
        a.reject_at(t);
        assert_eq!(a.remaining_at(t), Duration::from_secs(60));
    }
}
