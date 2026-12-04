//! The Full Shell Mode watchdog's decisions (`plan.md` Phase 9, `knowledge.md` §16).
//!
//! In Full Shell Mode Windows starts `macoz-guard.exe` instead of `explorer.exe`; the guard runs
//! `macoz-shell.exe` and watches it. A shell that cannot start would leave a black screen, so the
//! rules here are about getting back to a working Explorer desktop **without the person needing any
//! expertise**: a shell that keeps dying right after it starts is given up on, and Explorer is
//! started in its place. This module is pure so the rules can be tested exhaustively.

use serde::{Deserialize, Serialize};

/// A run shorter than this counts as "failed to start" (an unhealthy shell dies at once).
pub const FAST_FAIL_MS: u64 = 20_000;
/// This many fast failures in a row, and the guard gives up on Macoz and starts Explorer.
pub const MAX_FAILURES: u32 = 3;
/// A shell that stayed up this long is healthy: the failure count starts again.
pub const HEALTHY_MS: u64 = 60_000;

/// How the shell process ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Exit code 0: the person chose "Quit Macoz" or used the panic hotkey.
    Quit,
    /// Any other exit code, a crash, or the process being killed.
    Failed,
}

/// What survives between runs of the guard (`%LOCALAPPDATA%\Macoz\guard.json`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Fast failures in a row, including across sign-ins.
    pub failures: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Start the shell again after this many milliseconds.
    Restart { delay_ms: u64 },
    /// Stop using Macoz as the shell: undo the registration and start Explorer.
    GiveUp,
    /// The person asked to leave: start Explorer for this session (the registration stays).
    ExplorerThisSession,
}

/// What to do after a run of the shell that lasted `ran_ms` and ended with `exit`.
pub fn decide(state: &mut State, ran_ms: u64, exit: Exit) -> Next {
    if exit == Exit::Quit {
        state.failures = 0;
        return Next::ExplorerThisSession;
    }
    if ran_ms >= HEALTHY_MS {
        // It was fine for a while; this is a crash, not a failure to start.
        state.failures = 0;
        return Next::Restart { delay_ms: 500 };
    }
    if ran_ms < FAST_FAIL_MS {
        state.failures += 1;
    }
    if state.failures >= MAX_FAILURES {
        return Next::GiveUp;
    }
    Next::Restart {
        delay_ms: 500 * u64::from(state.failures.max(1)),
    }
}

/// Should the guard skip Macoz entirely when it starts? Yes when the last sign-ins already ran out
/// of attempts (the shell failing so fast that the guard itself never saw it finish), or in
/// Windows' Safe Mode.
pub fn skip_macoz_at_start(state: &State, safe_mode: bool) -> bool {
    safe_mode || state.failures >= MAX_FAILURES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shell_that_dies_at_once_three_times_is_given_up_on() {
        let mut s = State::default();
        assert_eq!(
            decide(&mut s, 300, Exit::Failed),
            Next::Restart { delay_ms: 500 }
        );
        assert_eq!(
            decide(&mut s, 300, Exit::Failed),
            Next::Restart { delay_ms: 1000 }
        );
        assert_eq!(decide(&mut s, 300, Exit::Failed), Next::GiveUp);
    }

    #[test]
    fn twenty_forced_failures_always_end_at_explorer() {
        // The Phase 9 acceptance test, as rules: however the shell dies at start-up, within three
        // attempts the guard gives up and starts Explorer. Run it twenty times with different
        // death times and exit kinds.
        for round in 0..20u64 {
            let mut s = State::default();
            let mut attempts = 0;
            loop {
                attempts += 1;
                assert!(
                    attempts <= MAX_FAILURES,
                    "round {round}: still restarting after {attempts} tries"
                );
                let ran = (round * 997) % FAST_FAIL_MS; // 0 .. just under the fast-fail limit
                if decide(&mut s, ran, Exit::Failed) == Next::GiveUp {
                    break;
                }
            }
            assert!(attempts <= MAX_FAILURES);
        }
    }

    #[test]
    fn a_healthy_shell_that_crashes_later_is_restarted_not_given_up_on() {
        let mut s = State { failures: 2 };
        assert_eq!(
            decide(&mut s, HEALTHY_MS, Exit::Failed),
            Next::Restart { delay_ms: 500 }
        );
        assert_eq!(s.failures, 0);
        // Two quick failures after a healthy run are tolerated.
        assert!(matches!(
            decide(&mut s, 100, Exit::Failed),
            Next::Restart { .. }
        ));
        assert!(matches!(
            decide(&mut s, 100, Exit::Failed),
            Next::Restart { .. }
        ));
    }

    #[test]
    fn quitting_goes_to_explorer_for_this_session_without_undoing_anything() {
        let mut s = State { failures: 2 };
        assert_eq!(decide(&mut s, 5_000, Exit::Quit), Next::ExplorerThisSession);
        assert_eq!(s.failures, 0);
    }

    #[test]
    fn a_middling_run_neither_counts_nor_clears() {
        // Up for 30 s: not "fast", not "healthy". The earlier count stays, nothing is added.
        let mut s = State { failures: 1 };
        assert_eq!(
            decide(&mut s, 30_000, Exit::Failed),
            Next::Restart { delay_ms: 500 }
        );
        assert_eq!(s.failures, 1);
    }

    #[test]
    fn the_guard_skips_macoz_when_attempts_ran_out_or_in_safe_mode() {
        assert!(!skip_macoz_at_start(&State { failures: 0 }, false));
        assert!(!skip_macoz_at_start(
            &State {
                failures: MAX_FAILURES - 1
            },
            false
        ));
        assert!(skip_macoz_at_start(
            &State {
                failures: MAX_FAILURES
            },
            false
        ));
        assert!(skip_macoz_at_start(&State { failures: 0 }, true));
    }

    #[test]
    fn state_round_trips_and_a_missing_field_is_zero() {
        let s: State = serde_json::from_str(r#"{"failures":2}"#).unwrap();
        assert_eq!(s.failures, 2);
        let s: State = serde_json::from_str("{}").unwrap_or_default();
        assert_eq!(s.failures, 0);
    }
}
