//! Connection state machine (per device).
//!
//! ```text
//! Disconnected ──StartSearch──▶ Searching ──DeviceReady──▶ Connected ──MirrorStart──▶ Mirroring
//!      │  ▲                        │                        ▲   │                     │
//!      │  │                        └─Unauthorized/Timeout─▶ Error ◀── MirrorFailed ───┤
//!      │  │                                                 │   │                     │
//!      └─PairStart──▶ Pairing ──PairOk──▶ Searching          │   └──DeviceLost(wifi)──▶ Reconnecting(n)
//!                        └──PairFailed──▶ Error             │                            │  ▲
//!                                                           │       DeviceReady ◀────────┘  │ ReconnectFailed (n<5)
//!   Disconnect (any state) ──▶ Disconnected                  └──── n ≥ 5 ──▶ Error(ReconnectExhausted)
//! ```
//!
//! Every transition not listed in [`transition`] is rejected.

use crate::domain::backoff::MAX_RECONNECT_ATTEMPTS;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailReason {
    Unauthorized,
    NotFound,
    PairingFailed,
    MirrorFailed,
    ReconnectExhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ConnState {
    Disconnected,
    Searching,
    Pairing,
    Connected,
    Mirroring,
    Reconnecting { attempt: u8 },
    Error { reason: FailReason },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "search/pairing/reconnect events are emitted from step d on"
    )
)]
pub enum ConnEvent {
    StartSearch,
    SearchTimeout,
    DeviceReady,
    DeviceUnauthorized,
    /// The device vanished from `adb devices`; `wireless` decides whether an
    /// automatic reconnect is attempted.
    DeviceLost {
        wireless: bool,
    },
    PairStart,
    PairOk,
    PairFailed,
    MirrorStart,
    MirrorEnded,
    MirrorFailed,
    ReconnectFailed,
    Disconnect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid transition from {from:?} on {event:?}")]
pub struct InvalidTransition {
    pub from: ConnState,
    pub event: ConnEvent,
}

pub fn transition(from: ConnState, event: ConnEvent) -> Result<ConnState, InvalidTransition> {
    use ConnEvent as E;
    use ConnState as S;
    let lost = |wireless: bool| {
        if wireless {
            S::Reconnecting { attempt: 1 }
        } else {
            S::Disconnected
        }
    };
    let next = match (from, event) {
        (_, E::Disconnect) => S::Disconnected,

        (S::Disconnected | S::Error { .. }, E::StartSearch) => S::Searching,
        (S::Disconnected | S::Error { .. }, E::PairStart) => S::Pairing,
        (S::Disconnected | S::Searching | S::Error { .. }, E::DeviceReady) => S::Connected,
        (S::Disconnected | S::Searching, E::DeviceUnauthorized) => S::Error {
            reason: FailReason::Unauthorized,
        },
        (S::Searching, E::SearchTimeout) => S::Error {
            reason: FailReason::NotFound,
        },

        (S::Pairing, E::PairOk) => S::Searching,
        (S::Pairing, E::PairFailed) => S::Error {
            reason: FailReason::PairingFailed,
        },

        (S::Connected, E::MirrorStart) => S::Mirroring,
        (S::Connected, E::DeviceReady) => S::Connected,
        (S::Connected | S::Mirroring, E::DeviceLost { wireless }) => lost(wireless),

        (S::Mirroring, E::MirrorEnded) => S::Connected,
        (S::Mirroring, E::MirrorFailed) => S::Error {
            reason: FailReason::MirrorFailed,
        },
        (S::Mirroring, E::DeviceReady) => S::Mirroring,

        (S::Reconnecting { .. }, E::DeviceReady) => S::Connected,
        (S::Reconnecting { attempt }, E::ReconnectFailed) => {
            if attempt >= MAX_RECONNECT_ATTEMPTS {
                S::Error {
                    reason: FailReason::ReconnectExhausted,
                }
            } else {
                S::Reconnecting {
                    attempt: attempt + 1,
                }
            }
        }

        _ => return Err(InvalidTransition { from, event }),
    };
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ConnEvent as E;
    use ConnState as S;

    fn run(start: ConnState, events: &[ConnEvent]) -> Result<ConnState, InvalidTransition> {
        events.iter().try_fold(start, |s, e| transition(s, *e))
    }

    #[test]
    fn usb_happy_path() {
        assert_eq!(
            run(
                S::Disconnected,
                &[E::DeviceReady, E::MirrorStart, E::MirrorEnded]
            ),
            Ok(S::Connected)
        );
    }

    #[test]
    fn wifi_pairing_path() {
        assert_eq!(
            run(
                S::Disconnected,
                &[E::PairStart, E::PairOk, E::DeviceReady, E::MirrorStart]
            ),
            Ok(S::Mirroring)
        );
        assert_eq!(
            run(S::Disconnected, &[E::PairStart, E::PairFailed]),
            Ok(S::Error {
                reason: FailReason::PairingFailed
            })
        );
    }

    #[test]
    fn usb_loss_disconnects_without_reconnect() {
        assert_eq!(
            run(
                S::Disconnected,
                &[
                    E::DeviceReady,
                    E::MirrorStart,
                    E::DeviceLost { wireless: false }
                ]
            ),
            Ok(S::Disconnected)
        );
    }

    #[test]
    fn wifi_loss_reconnects_up_to_five_times() {
        let mut s = run(
            S::Disconnected,
            &[E::DeviceReady, E::DeviceLost { wireless: true }],
        )
        .unwrap_or(S::Disconnected);
        assert_eq!(s, S::Reconnecting { attempt: 1 });
        for n in 2..=5 {
            s = transition(s, E::ReconnectFailed).unwrap_or(S::Disconnected);
            assert_eq!(s, S::Reconnecting { attempt: n });
        }
        assert_eq!(
            transition(s, E::ReconnectFailed),
            Ok(S::Error {
                reason: FailReason::ReconnectExhausted
            })
        );
    }

    #[test]
    fn reconnect_success_returns_to_connected() {
        assert_eq!(
            transition(S::Reconnecting { attempt: 3 }, E::DeviceReady),
            Ok(S::Connected)
        );
    }

    #[test]
    fn disconnect_is_always_allowed() {
        for s in [
            S::Disconnected,
            S::Searching,
            S::Pairing,
            S::Connected,
            S::Mirroring,
            S::Reconnecting { attempt: 2 },
            S::Error {
                reason: FailReason::NotFound,
            },
        ] {
            assert_eq!(transition(s, E::Disconnect), Ok(S::Disconnected));
        }
    }

    #[test]
    fn rejects_invalid_transitions() {
        let invalid = [
            (S::Disconnected, E::MirrorStart),
            (S::Searching, E::MirrorStart),
            (S::Pairing, E::MirrorStart),
            (S::Mirroring, E::MirrorStart),
            (S::Connected, E::PairOk),
            (S::Disconnected, E::MirrorEnded),
            (S::Connected, E::ReconnectFailed),
            (S::Reconnecting { attempt: 1 }, E::MirrorStart),
            (
                S::Error {
                    reason: FailReason::MirrorFailed,
                },
                E::MirrorStart,
            ),
        ];
        for (s, e) in invalid {
            assert_eq!(
                transition(s, e),
                Err(InvalidTransition { from: s, event: e })
            );
        }
    }

    #[test]
    fn search_timeout_and_unauthorized() {
        assert_eq!(
            run(S::Disconnected, &[E::StartSearch, E::SearchTimeout]),
            Ok(S::Error {
                reason: FailReason::NotFound
            })
        );
        assert_eq!(
            run(S::Disconnected, &[E::StartSearch, E::DeviceUnauthorized]),
            Ok(S::Error {
                reason: FailReason::Unauthorized
            })
        );
    }

    #[test]
    fn error_recovery() {
        let err = S::Error {
            reason: FailReason::Unauthorized,
        };
        assert_eq!(transition(err, E::DeviceReady), Ok(S::Connected));
        assert_eq!(transition(err, E::StartSearch), Ok(S::Searching));
        assert_eq!(transition(err, E::PairStart), Ok(S::Pairing));
    }
}
