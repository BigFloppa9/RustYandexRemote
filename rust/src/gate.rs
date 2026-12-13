//! Per-user operation exclusion and bounded monotonic rate limiting.
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const MAX_USERS: usize = 1024;
#[derive(Default)]
struct State {
    active: HashSet<i64>,
    last: HashMap<i64, Instant>,
}

#[derive(Clone, Default)]
pub struct Gate {
    state: Arc<Mutex<State>>,
}

pub struct Permit {
    user: i64,
    state: Arc<Mutex<State>>,
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .remove(&self.user);
    }
}

impl Gate {
    pub fn acquire(
        &self,
        user: i64,
        mutation: bool,
        interval: Duration,
        now: Instant,
    ) -> Option<Permit> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.active.contains(&user)
            || (mutation
                && state
                    .last
                    .get(&user)
                    .is_some_and(|last| now.saturating_duration_since(*last) < interval))
        {
            return None;
        }
        if mutation {
            if !state.last.contains_key(&user) && state.last.len() >= MAX_USERS {
                if let Some(oldest) = state
                    .last
                    .iter()
                    .min_by_key(|(_, time)| *time)
                    .map(|(user, _)| *user)
                {
                    state.last.remove(&oldest);
                }
            }
            state.last.insert(user, now);
        }
        state.active.insert(user);
        Some(Permit {
            user,
            state: Arc::clone(&self.state),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_same_user_and_releases_when_cancelled() {
        let gate = Gate::default();
        let now = Instant::now();
        let permit = gate.acquire(1, true, Duration::from_secs(1), now).unwrap();
        assert!(gate
            .acquire(1, false, Duration::from_secs(1), now)
            .is_none());
        assert!(gate
            .acquire(2, false, Duration::from_secs(1), now)
            .is_some());
        drop(permit);
        assert!(gate.acquire(1, true, Duration::from_secs(1), now).is_none());
        assert!(gate
            .acquire(1, false, Duration::from_secs(1), now)
            .is_some());
        assert!(gate
            .acquire(
                1,
                true,
                Duration::from_secs(1),
                now + Duration::from_secs(1)
            )
            .is_some());
    }
}
