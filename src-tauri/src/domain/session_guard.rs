//! Time limits for sessions (pure logic, time is passed in so it can be tested).
//!
//! - **Session limit:** every mirroring session ends after `session` (default
//!   60 min). Two minutes before the end the user is warned and can extend the
//!   session explicitly (one more full period per click).
//! - **Idle limit:** if nothing is mirrored and the app was not used for
//!   `idle` minutes, wireless connections are closed.
//!
//! "App use" is reported by the app window itself (pointer, keyboard, focus).
//! There is deliberately no system-wide input hook (that would be a keylogger).

use crate::domain::validate::Serial;
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const WARN_BEFORE: Duration = Duration::from_secs(120);

pub const SESSION_MINUTES: (u32, u32) = (5, 480);
pub const IDLE_MINUTES: (u32, u32) = (1, 240);
pub const DEFAULT_SESSION_MINUTES: u32 = 60;
pub const DEFAULT_IDLE_MINUTES: u32 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub session: Duration,
    pub idle: Duration,
}

impl Limits {
    pub fn from_minutes(session: u32, idle: u32) -> Self {
        Self {
            session: Duration::from_secs(u64::from(session) * 60),
            idle: Duration::from_secs(u64::from(idle) * 60),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardAction {
    /// Session ends soon; the UI offers to extend it.
    Warn { serial: Serial, remaining: Duration },
    /// Session limit reached: stop mirroring and disconnect the device.
    EndSession { serial: Serial },
    /// Idle limit reached: disconnect all wireless devices.
    IdleDisconnect,
}

struct Entry {
    deadline: Instant,
    warned: bool,
}

pub struct SessionGuard {
    sessions: HashMap<Serial, Entry>,
    /// Last app use or end of the last session.
    last_active: Instant,
    idle_fired: bool,
}

impl SessionGuard {
    pub fn new(now: Instant) -> Self {
        Self {
            sessions: HashMap::new(),
            last_active: now,
            idle_fired: false,
        }
    }

    pub fn mirror_started(&mut self, serial: &Serial, now: Instant, limits: &Limits) {
        self.sessions.insert(
            serial.clone(),
            Entry {
                deadline: now + limits.session,
                warned: false,
            },
        );
        self.touch(now);
    }

    pub fn mirror_ended(&mut self, serial: &Serial, now: Instant) {
        if self.sessions.remove(serial).is_some() {
            self.touch(now);
        }
    }

    /// App window was used.
    pub fn activity(&mut self, now: Instant) {
        self.touch(now);
    }

    fn touch(&mut self, now: Instant) {
        self.last_active = now;
        self.idle_fired = false;
    }

    /// Extends a running session by one full period. False if not running.
    pub fn extend(&mut self, serial: &Serial, now: Instant, limits: &Limits) -> bool {
        match self.sessions.get_mut(serial) {
            Some(e) => {
                e.deadline = now + limits.session;
                e.warned = false;
                true
            }
            None => false,
        }
    }

    /// Time until a session ends, if it is running.
    #[cfg(test)]
    pub fn remaining(&self, serial: &Serial, now: Instant) -> Option<Duration> {
        self.sessions
            .get(serial)
            .map(|e| e.deadline.saturating_duration_since(now))
    }

    /// Call regularly. `has_wifi`: wireless devices connected through the app.
    pub fn tick(&mut self, now: Instant, limits: &Limits, has_wifi: bool) -> Vec<GuardAction> {
        let mut out = Vec::new();
        let mut ended = Vec::new();
        for (serial, e) in &mut self.sessions {
            if now >= e.deadline {
                ended.push(serial.clone());
            } else if !e.warned && e.deadline - now <= WARN_BEFORE {
                e.warned = true;
                out.push(GuardAction::Warn {
                    serial: serial.clone(),
                    remaining: e.deadline - now,
                });
            }
        }
        for serial in ended {
            self.sessions.remove(&serial);
            self.last_active = now;
            out.push(GuardAction::EndSession { serial });
        }
        if self.sessions.is_empty()
            && has_wifi
            && !self.idle_fired
            && now.saturating_duration_since(self.last_active) >= limits.idle
        {
            self.idle_fired = true;
            out.push(GuardAction::IdleDisconnect);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: &str) -> Serial {
        Serial::parse(n).unwrap_or_else(|_| unreachable!())
    }

    const L: Limits = Limits {
        session: Duration::from_secs(600),
        idle: Duration::from_secs(300),
    };

    #[test]
    fn warns_once_then_ends() {
        let t0 = Instant::now();
        let mut g = SessionGuard::new(t0);
        g.mirror_started(&s("AAA"), t0, &L);
        assert!(g.tick(t0 + Duration::from_secs(400), &L, false).is_empty());
        let w = g.tick(t0 + Duration::from_secs(480), &L, false);
        assert_eq!(
            w,
            vec![GuardAction::Warn {
                serial: s("AAA"),
                remaining: Duration::from_secs(120)
            }]
        );
        assert!(g.tick(t0 + Duration::from_secs(500), &L, false).is_empty());
        assert_eq!(
            g.tick(t0 + Duration::from_secs(600), &L, false),
            vec![GuardAction::EndSession { serial: s("AAA") }]
        );
        // Ended sessions are gone.
        assert!(g.tick(t0 + Duration::from_secs(601), &L, false).is_empty());
    }

    #[test]
    fn extending_resets_deadline_and_warning() {
        let t0 = Instant::now();
        let mut g = SessionGuard::new(t0);
        g.mirror_started(&s("AAA"), t0, &L);
        let t1 = t0 + Duration::from_secs(500);
        assert_eq!(g.tick(t1, &L, false).len(), 1);
        assert!(g.extend(&s("AAA"), t1, &L));
        assert_eq!(g.remaining(&s("AAA"), t1), Some(Duration::from_secs(600)));
        assert!(g.tick(t1 + Duration::from_secs(400), &L, false).is_empty());
        assert_eq!(g.tick(t1 + Duration::from_secs(500), &L, false).len(), 1);
        assert!(!g.extend(&s("BBB"), t1, &L));
    }

    #[test]
    fn sessions_are_independent() {
        let t0 = Instant::now();
        let mut g = SessionGuard::new(t0);
        g.mirror_started(&s("AAA"), t0, &L);
        g.mirror_started(&s("BBB"), t0 + Duration::from_secs(300), &L);
        let a = g.tick(t0 + Duration::from_secs(600), &L, false);
        assert_eq!(a, vec![GuardAction::EndSession { serial: s("AAA") }]);
        assert!(g
            .remaining(&s("BBB"), t0 + Duration::from_secs(600))
            .is_some());
    }

    #[test]
    fn idle_disconnect_fires_once_and_only_with_wifi() {
        let t0 = Instant::now();
        let mut g = SessionGuard::new(t0);
        let late = t0 + Duration::from_secs(301);
        assert!(g.tick(late, &L, false).is_empty(), "nothing to disconnect");
        assert_eq!(g.tick(late, &L, true), vec![GuardAction::IdleDisconnect]);
        assert!(g.tick(late + Duration::from_secs(60), &L, true).is_empty());
    }

    #[test]
    fn app_use_and_mirroring_postpone_idle() {
        let t0 = Instant::now();
        let mut g = SessionGuard::new(t0);
        g.activity(t0 + Duration::from_secs(250));
        assert!(g.tick(t0 + Duration::from_secs(400), &L, true).is_empty());
        assert_eq!(g.tick(t0 + Duration::from_secs(551), &L, true).len(), 1);

        // While mirroring there is no idle disconnect; the clock restarts when it ends.
        let mut g = SessionGuard::new(t0);
        g.mirror_started(&s("AAA"), t0, &L);
        let t = t0 + Duration::from_secs(590);
        assert!(g
            .tick(t, &L, true)
            .iter()
            .all(|a| !matches!(a, GuardAction::IdleDisconnect)));
        g.mirror_ended(&s("AAA"), t);
        assert!(g.tick(t + Duration::from_secs(200), &L, true).is_empty());
        assert_eq!(
            g.tick(t + Duration::from_secs(300), &L, true),
            vec![GuardAction::IdleDisconnect]
        );
        // New activity re-arms it.
        g.activity(t + Duration::from_secs(310));
        assert_eq!(
            g.tick(t + Duration::from_secs(610), &L, true),
            vec![GuardAction::IdleDisconnect]
        );
    }

    #[test]
    fn limits_from_minutes() {
        let l = Limits::from_minutes(60, 15);
        assert_eq!(l.session, Duration::from_secs(3600));
        assert_eq!(l.idle, Duration::from_secs(900));
    }
}
