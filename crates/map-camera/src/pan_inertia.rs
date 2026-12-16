// Copyright (c) 2025-2026 Artem Bobkin.
// SPDX-License-Identifier: MIT

//! The globe's pan inertia: after a fling the globe keeps turning, its
//! speed halving every half life until it drops under the stop speed. The
//! web's `GlobeCameraPanInertia` (`ui/gestures/globe-camera-pan-inertia.ts`,
//! the Swift `GlobeCameraPanInertia`), on the maths in `follow`. Velocities
//! and translations are in points (the web's CSS pixels); the host pans by
//! the translations as a drag would.

use crate::follow::{clamped_delta_time, pan_inertia_decayed_velocity, pan_inertia_initial_velocity, pan_inertia_should_start, pan_inertia_should_stop};
use crate::settings::CameraSettings;

/// The inertia's settings, sanitised: a non-finite value falls back to a default, a negative one to zero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanInertiaConfiguration {
    pub is_enabled: bool,
    pub half_life: f64,
    pub activation_velocity: f64,
    pub stop_velocity: f64,
    pub maximum_initial_velocity: f64,
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

impl PanInertiaConfiguration {
    pub fn new(is_enabled: bool, half_life: f64, activation_velocity: f64, stop_velocity: f64, maximum_initial_velocity: f64) -> PanInertiaConfiguration {
        PanInertiaConfiguration {
            is_enabled,
            half_life: finite_or(half_life, 0.28).max(0.001),
            activation_velocity: finite_or(activation_velocity, 0.0).max(0.0),
            stop_velocity: finite_or(stop_velocity, 0.0).max(0.0),
            maximum_initial_velocity: finite_or(maximum_initial_velocity, 0.0).max(0.0),
        }
    }

    /// The camera settings' `globe_pan_inertia_*`.
    pub fn from_settings(settings: &CameraSettings) -> PanInertiaConfiguration {
        PanInertiaConfiguration::new(settings.globe_pan_inertia_enabled, settings.globe_pan_inertia_half_life, settings.globe_pan_inertia_activation_velocity, settings.globe_pan_inertia_stop_velocity, settings.globe_pan_inertia_max_initial_velocity)
    }
}

/// One frame of the inertia: the translation to pan by, in points, and whether it carries on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanInertiaStep {
    pub translation: [f64; 2],
    pub is_active: bool,
}

/// The inertia's state: the velocity left and the last tick's time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanInertia {
    configuration: PanInertiaConfiguration,
    is_active: bool,
    velocity: [f64; 2],
    last_tick_time: Option<f64>,
}

impl PanInertia {
    pub fn new(configuration: PanInertiaConfiguration) -> PanInertia {
        PanInertia { configuration, is_active: false, velocity: [0.0; 2], last_tick_time: None }
    }

    pub fn is_active(&self) -> bool {
        self.is_active
    }

    /// New settings; turned off, a running inertia stops. Whether it still runs.
    pub fn update_configuration(&mut self, configuration: PanInertiaConfiguration) -> bool {
        self.configuration = configuration;
        if !configuration.is_enabled {
            self.cancel();
        }
        self.is_active
    }

    /// Starts from the release velocity, points per second, at `now`,
    /// seconds. False when it is too slow or the inertia is off.
    pub fn start(&mut self, velocity: [f64; 2], now: f64) -> bool {
        if !self.configuration.is_enabled || !pan_inertia_should_start(velocity, self.configuration.activation_velocity) {
            self.cancel();
            return false;
        }
        self.velocity = pan_inertia_initial_velocity(velocity, self.configuration.maximum_initial_velocity);
        self.last_tick_time = Some(now);
        self.is_active = true;
        true
    }

    /// The step to `now`: the distance covered since the last tick at the
    /// velocity then, and the velocity decayed over it.
    pub fn advance(&mut self, now: f64) -> PanInertiaStep {
        if !self.is_active {
            return PanInertiaStep { translation: [0.0; 2], is_active: false };
        }
        let Some(last) = self.last_tick_time else {
            self.last_tick_time = Some(now);
            return PanInertiaStep { translation: [0.0; 2], is_active: true };
        };
        let delta_time = clamped_delta_time(now - last);
        self.last_tick_time = Some(now);
        if !(delta_time > 0.0) {
            return PanInertiaStep { translation: [0.0; 2], is_active: true };
        }
        let translation = [self.velocity[0] * delta_time, self.velocity[1] * delta_time];
        self.velocity = pan_inertia_decayed_velocity(self.velocity, delta_time, self.configuration.half_life);
        if pan_inertia_should_stop(self.velocity, self.configuration.stop_velocity) {
            self.cancel();
        }
        PanInertiaStep { translation, is_active: self.is_active }
    }

    pub fn cancel(&mut self) {
        self.is_active = false;
        self.velocity = [0.0; 2];
        self.last_tick_time = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inertia() -> PanInertia {
        PanInertia::new(PanInertiaConfiguration::from_settings(&crate::test_support::day_camera()))
    }

    #[test]
    fn a_fling_carries_on_and_halves_its_speed_in_a_half_life() {
        let mut inertia = inertia();
        assert!(inertia.start([2000.0, 0.0], 10.0));
        // Ticks of 0.02 s (under the 0.05 s clamp) over 0.28 s: the speed halves.
        let mut covered = 0.0;
        let mut last = [0.0; 2];
        for tick in 1..=14 {
            let step = inertia.advance(10.0 + 0.02 * tick as f64);
            assert!(step.is_active);
            covered += step.translation[0];
            last = step.translation;
        }
        assert!(covered > 0.0 && last[1] == 0.0);
        let speed = inertia.advance(10.30).translation[0] / 0.02;
        assert!((speed - 1000.0).abs() < 1.0, "half the speed after 0.28 s: {speed}");
        // It runs down to the stop speed and ends.
        let mut now = 10.30;
        while inertia.is_active() {
            now += 0.016;
            inertia.advance(now);
            assert!(now < 13.0, "the inertia ends");
        }
        assert_eq!(inertia.advance(now + 0.016), PanInertiaStep { translation: [0.0; 2], is_active: false });
    }

    #[test]
    fn a_slow_release_or_an_inertia_turned_off_does_not_start() {
        let mut inertia = inertia();
        assert!(!inertia.start([300.0, 0.0], 0.0));
        assert!(!inertia.is_active());
        assert!(inertia.start([3000.0, 0.0], 0.0));
        assert!(!inertia.update_configuration(PanInertiaConfiguration::new(false, 0.28, 450.0, 60.0, 7000.0)));
        assert!(!inertia.start([3000.0, 0.0], 0.0));
    }

    #[test]
    fn a_fast_release_is_held_to_the_limit_and_the_settings_are_sanitised() {
        let mut inertia = inertia();
        assert!(inertia.start([0.0, -20_000.0], 0.0));
        let step = inertia.advance(0.01);
        assert!((step.translation[1] + 70.0).abs() < 1e-9, "7000 points per second for 0.01 s: {:?}", step.translation);
        // A long gap counts as the clamp's 0.05 s, not a jump.
        let mut paused = self::inertia();
        paused.start([1000.0, 0.0], 0.0);
        assert!((paused.advance(5.0).translation[0] - 50.0).abs() < 1e-9);
        let sanitised = PanInertiaConfiguration::new(true, f64::NAN, -1.0, f64::INFINITY, -5.0);
        assert_eq!(sanitised, PanInertiaConfiguration { is_enabled: true, half_life: 0.28, activation_velocity: 0.0, stop_velocity: 0.0, maximum_initial_velocity: 0.0 });
    }
}
