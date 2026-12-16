// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The retry windows of the tiles that failed, so that the map makes no
//! storm of requests under an error that lasts: a pause of each tile's own
//! that grows with its failures, and a pause of the whole stream after an
//! answer that says the server refuses everyone (401, 403, 429). The Swift
//! engine's `TileRetryController`, with its numbers.
//!
//! The controller holds no clock and no timer: every call is given the
//! time, in seconds on a clock that only goes forward, and a host that
//! draws on demand reads `earliest_next_retry` after a frame and draws
//! another one then. Without that frame a window ends in silence, and the
//! hole where the tile should be stays until the next gesture.
//!
//! When the network comes back, `retry_network_failures_now` forgets the
//! windows of the tiles whose request never reached a server: offline they
//! have grown to `maximum_backoff`, and the map would stand with its holes
//! that long after the network is there again.

use std::collections::HashMap;
use std::hash::Hash;

/// Why a tile could not be downloaded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DownloadFailure {
    /// The source wants a token the host has none of.
    MissingAuthorizationToken,
    /// 401.
    Unauthorized,
    /// 403.
    Forbidden,
    /// 404 where a missing tile is an error and not an empty tile.
    NotFound,
    /// 410.
    Gone,
    /// 429, with the pause the server asked for, in seconds.
    RateLimited { retry_after: Option<f64> },
    /// Another 5xx.
    Server,
    /// Another 4xx.
    Client,
    /// An answer that is not HTTP, or has no body.
    NoAnswer,
    /// The request never reached a server: no network, no route, a timeout.
    Network,
    /// The archive itself cannot be read, which is not one tile it lacks.
    ArchiveUnavailable,
}

impl DownloadFailure {
    /// The failure of an HTTP status that is not a success. `retry_after` is
    /// the answer's `Retry-After`, in seconds, read for a 429.
    pub fn of_status(status: u16, retry_after: Option<f64>) -> DownloadFailure {
        match status {
            401 => DownloadFailure::Unauthorized,
            403 => DownloadFailure::Forbidden,
            404 => DownloadFailure::NotFound,
            410 => DownloadFailure::Gone,
            429 => DownloadFailure::RateLimited { retry_after },
            400..=499 => DownloadFailure::Client,
            _ => DownloadFailure::Server,
        }
    }
}

/// Why a load failed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FailureReason {
    Download(DownloadFailure),
    /// The bytes are not a tile the parser reads. Asking again brings the
    /// same bytes, so the pause is long.
    ParseFailed,
    /// The parsed tile could not become GPU state. Passing, so it is backed
    /// off like a network error.
    MaterializeFailed,
    /// The host gave the load up: a stage held its slot past its deadline.
    Stalled,
}

/// The pauses, in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetryPolicy {
    /// The pause after a first passing failure, doubled by each one after it.
    pub base_backoff: f64,
    /// The longest a passing failure waits.
    pub maximum_backoff: f64,
    /// The doublings before the pause stops growing.
    pub maximum_exponent: u32,
    pub parse_failure_cooldown: f64,
    pub not_found_cooldown: f64,
    pub missing_authorization_token_cooldown: f64,
    pub auth_cooldown: f64,
    pub generic_client_cooldown: f64,
    pub rate_limit_cooldown: f64,
    /// The pause of every tile after a 401 or a 403.
    pub global_auth_cooldown: f64,
    /// The pause of every tile after a 429.
    pub global_rate_limit_cooldown: f64,
}

impl Default for RetryPolicy {
    fn default() -> RetryPolicy {
        RetryPolicy {
            base_backoff: 0.5,
            maximum_backoff: 30.0,
            maximum_exponent: 6,
            parse_failure_cooldown: 120.0,
            not_found_cooldown: 600.0,
            missing_authorization_token_cooldown: 30.0,
            auth_cooldown: 30.0,
            generic_client_cooldown: 60.0,
            rate_limit_cooldown: 5.0,
            global_auth_cooldown: 15.0,
            global_rate_limit_cooldown: 2.0,
        }
    }
}

struct RetryState {
    failures: u32,
    next_retry_at: f64,
    /// The request never reached a server: what a returning network ends.
    is_network_failure: bool,
}

/// The retry windows of a map's tiles, keyed by whatever the host names a
/// tile by.
pub struct TileRetryController<K> {
    policy: RetryPolicy,
    states: HashMap<K, RetryState>,
    global_blocked_until: Option<f64>,
}

impl<K: Eq + Hash> Default for TileRetryController<K> {
    fn default() -> TileRetryController<K> {
        TileRetryController::new(RetryPolicy::default())
    }
}

impl<K: Eq + Hash> TileRetryController<K> {
    pub fn new(policy: RetryPolicy) -> TileRetryController<K> {
        TileRetryController { policy, states: HashMap::new(), global_blocked_until: None }
    }

    /// Whether nothing is held back: no tile has failed and the stream is
    /// not paused. A host that asks about every wanted tile every frame
    /// skips the asking while this says so.
    pub fn is_idle(&self) -> bool {
        self.states.is_empty() && self.global_blocked_until.is_none()
    }

    /// Whether the tile must not be asked for now: the stream's pause, or
    /// the tile's own.
    pub fn should_block(&mut self, tile: &K, now: f64) -> bool {
        self.clear_expired_global_block(now);
        if self.global_blocked_until.is_some() {
            return true;
        }
        self.states.get(tile).is_some_and(|state| now < state.next_retry_at)
    }

    /// A tile that landed: its failures are forgotten.
    pub fn register_success(&mut self, tile: &K, now: f64) {
        self.states.remove(tile);
        self.clear_expired_global_block(now);
    }

    /// A tile that failed: its next window, and the stream's when the
    /// failure is everyone's.
    pub fn register_failure(&mut self, tile: K, reason: FailureReason, now: f64) {
        let failures = self.states.get(&tile).map_or(0, |state| state.failures);
        let next_retry_at = now + self.retry_delay(reason, failures);
        let is_network_failure = reason == FailureReason::Download(DownloadFailure::Network);
        self.states.insert(tile, RetryState { failures: failures + 1, next_retry_at, is_network_failure });
        if let Some(delay) = self.global_retry_delay(reason) {
            let until = now + delay;
            self.global_blocked_until = Some(self.global_blocked_until.map_or(until, |current| current.max(until)));
        }
    }

    /// The nearest moment after `now` a held tile may be asked for again:
    /// when the host draws its next frame. The windows already over are
    /// left out, since the frame that asks for their tiles needs no waking
    /// and would otherwise be asked for without end. The stream's pause
    /// wins: no tile is let through before it.
    pub fn earliest_next_retry(&mut self, now: f64) -> Option<f64> {
        self.clear_expired_global_block(now);
        if let Some(until) = self.global_blocked_until {
            return Some(until);
        }
        self.states.values().map(|state| state.next_retry_at).filter(|&at| at > now).reduce(f64::min)
    }

    /// Keeps the windows of the tiles the frame still wants: a tile the
    /// camera has left wakes no frame.
    pub fn retain_only(&mut self, mut is_wanted: impl FnMut(&K) -> bool, now: f64) {
        self.states.retain(|tile, _| is_wanted(tile));
        self.clear_expired_global_block(now);
    }

    /// The network is back: forgets the windows of the tiles whose request
    /// never reached a server, so the next frame asks for them at once and
    /// a new failure starts from the base pause. What a server answered and
    /// the stream's pause stay: the network coming back says nothing of
    /// those. Returns whether any tile was let go.
    pub fn retry_network_failures_now(&mut self) -> bool {
        let before = self.states.len();
        self.states.retain(|_, state| !state.is_network_failure);
        self.states.len() != before
    }

    /// Forgets everything.
    pub fn reset(&mut self) {
        self.states.clear();
        self.global_blocked_until = None;
    }

    /// The tiles held back, for a host's debug view.
    pub fn held_count(&self) -> usize {
        self.states.len()
    }

    fn clear_expired_global_block(&mut self, now: f64) {
        if self.global_blocked_until.is_some_and(|until| until <= now) {
            self.global_blocked_until = None;
        }
    }

    fn retry_delay(&self, reason: FailureReason, failures: u32) -> f64 {
        let policy = &self.policy;
        match reason {
            FailureReason::ParseFailed => policy.parse_failure_cooldown,
            FailureReason::Stalled | FailureReason::MaterializeFailed => self.exponential_backoff(failures),
            FailureReason::Download(failure) => match failure {
                DownloadFailure::MissingAuthorizationToken => policy.missing_authorization_token_cooldown,
                DownloadFailure::Unauthorized | DownloadFailure::Forbidden => policy.auth_cooldown,
                DownloadFailure::NotFound | DownloadFailure::Gone => policy.not_found_cooldown,
                DownloadFailure::RateLimited { retry_after } => retry_after.unwrap_or(0.0).max(policy.rate_limit_cooldown),
                DownloadFailure::Client => policy.generic_client_cooldown,
                DownloadFailure::Server | DownloadFailure::Network | DownloadFailure::NoAnswer | DownloadFailure::ArchiveUnavailable => self.exponential_backoff(failures),
            },
        }
    }

    fn global_retry_delay(&self, reason: FailureReason) -> Option<f64> {
        match reason {
            FailureReason::Download(DownloadFailure::MissingAuthorizationToken | DownloadFailure::Unauthorized | DownloadFailure::Forbidden) => Some(self.policy.global_auth_cooldown),
            FailureReason::Download(DownloadFailure::RateLimited { retry_after }) => Some(retry_after.unwrap_or(0.0).max(self.policy.global_rate_limit_cooldown)),
            _ => None,
        }
    }

    fn exponential_backoff(&self, failures: u32) -> f64 {
        let exponent = failures.min(self.policy.maximum_exponent);
        (self.policy.base_backoff * f64::powi(2.0, exponent as i32)).min(self.policy.maximum_backoff)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NETWORK: FailureReason = FailureReason::Download(DownloadFailure::Network);

    fn controller() -> TileRetryController<u32> {
        TileRetryController::default()
    }

    #[test]
    fn a_tile_that_never_failed_is_asked_for() {
        let mut retry = controller();
        assert!(retry.is_idle());
        assert!(!retry.should_block(&1, 0.0));
        assert_eq!(retry.earliest_next_retry(0.0), None);
    }

    #[test]
    fn the_pause_doubles_up_to_the_maximum() {
        let mut retry = controller();
        let mut now = 0.0;
        for expected in [0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 30.0, 30.0] {
            retry.register_failure(1, NETWORK, now);
            assert_eq!(retry.earliest_next_retry(now), Some(now + expected));
            assert!(retry.should_block(&1, now + expected - 0.01));
            assert!(!retry.should_block(&1, now + expected));
            now += expected;
        }
    }

    #[test]
    fn a_success_forgets_the_failures() {
        let mut retry = controller();
        retry.register_failure(1, NETWORK, 0.0);
        retry.register_failure(1, NETWORK, 1.0);
        retry.register_success(&1, 2.0);
        assert!(retry.is_idle());
        retry.register_failure(1, NETWORK, 3.0);
        assert_eq!(retry.earliest_next_retry(3.0), Some(3.5));
    }

    #[test]
    fn the_windows_already_over_wake_no_frame() {
        let mut retry = controller();
        retry.register_failure(1, NETWORK, 0.0);
        retry.register_failure(2, FailureReason::ParseFailed, 0.0);
        assert_eq!(retry.earliest_next_retry(0.0), Some(0.5));
        // The first window is over and its record is still there: the second one is the next.
        assert_eq!(retry.earliest_next_retry(1.0), Some(120.0));
        assert_eq!(retry.earliest_next_retry(121.0), None);
    }

    #[test]
    fn a_refusal_of_everyone_pauses_every_tile() {
        let mut retry = controller();
        retry.register_failure(1, FailureReason::Download(DownloadFailure::of_status(403, None)), 0.0);
        assert!(retry.should_block(&2, 14.9));
        assert_eq!(retry.earliest_next_retry(1.0), Some(15.0));
        assert!(!retry.should_block(&2, 15.0));
        assert!(retry.should_block(&1, 15.0));
        assert!(!retry.should_block(&1, 30.0));
    }

    #[test]
    fn a_rate_limit_waits_as_long_as_the_server_asks() {
        let mut retry = controller();
        retry.register_failure(1, FailureReason::Download(DownloadFailure::of_status(429, Some(40.0))), 0.0);
        assert!(retry.should_block(&2, 39.0));
        assert!(!retry.should_block(&1, 40.0));
        let mut retry = controller();
        retry.register_failure(1, FailureReason::Download(DownloadFailure::of_status(429, None)), 0.0);
        assert!(retry.should_block(&2, 1.9));
        assert!(!retry.should_block(&2, 2.0));
        assert!(retry.should_block(&1, 4.9));
        assert!(!retry.should_block(&1, 5.0));
    }

    #[test]
    fn the_statuses_are_told_apart() {
        assert_eq!(DownloadFailure::of_status(401, None), DownloadFailure::Unauthorized);
        assert_eq!(DownloadFailure::of_status(418, None), DownloadFailure::Client);
        assert_eq!(DownloadFailure::of_status(503, None), DownloadFailure::Server);
    }

    #[test]
    fn only_the_wanted_tiles_keep_their_windows() {
        let mut retry = controller();
        retry.register_failure(1, NETWORK, 0.0);
        retry.register_failure(2, NETWORK, 0.0);
        retry.retain_only(|tile| *tile == 2, 0.0);
        assert!(!retry.should_block(&1, 0.1));
        assert!(retry.should_block(&2, 0.1));
        assert_eq!(retry.held_count(), 1);
    }

    #[test]
    fn a_returning_network_frees_what_never_reached_a_server() {
        let mut retry = controller();
        for now in [0.0, 0.5, 1.5, 3.5] {
            retry.register_failure(1, NETWORK, now);
        }
        retry.register_failure(2, FailureReason::Download(DownloadFailure::Server), 3.5);
        retry.register_failure(3, FailureReason::ParseFailed, 3.5);
        assert!(retry.should_block(&1, 4.0));
        assert!(retry.retry_network_failures_now());
        assert!(!retry.should_block(&1, 4.0));
        assert!(retry.should_block(&2, 3.9));
        assert!(retry.should_block(&3, 4.0));
        // A new failure starts from the base pause.
        retry.register_failure(1, NETWORK, 4.0);
        assert!(!retry.should_block(&1, 4.5));
        assert!(retry.retry_network_failures_now());
        assert_eq!(retry.held_count(), 2);
    }

    #[test]
    fn a_returning_network_leaves_the_pause_of_the_stream() {
        let mut retry = controller();
        retry.register_failure(1, FailureReason::Download(DownloadFailure::Unauthorized), 0.0);
        assert!(!retry.retry_network_failures_now());
        assert!(retry.should_block(&2, 1.0));
    }
}
