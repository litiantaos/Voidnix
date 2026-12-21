//! 只有唤醒期间才有心跳。屏幕决策只接收一份采样值，便于离线复现合盖和热插拔。
use super::policy::{self, ScreenDimAction, BRIGHTNESS_LIT_THRESHOLD};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Display {
    closed: bool,
    sample: Option<f32>,
    pub target: Option<f32>,
    last_sleep: Option<Instant>,
    last_dim: Option<Instant>,
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Change {
    pub hold: bool,
    pub set: Option<f32>,
    pub sleep: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Screen {
    pub lid: Option<bool>,
    pub external: bool,
    pub light: Option<f32>,
}

impl Display {
    pub fn advance(&mut self, screen: Screen, privacy: bool, dim: bool, now: Instant) -> Change {
        let Screen {
            lid,
            external,
            light,
        } = screen;
        let since = |last: Option<Instant>| {
            last.map_or(Duration::MAX, |t| now.saturating_duration_since(t))
        };
        let was = self.closed;
        self.closed = lid.unwrap_or(was);
        let lit = light.filter(|v| *v > BRIGHTNESS_LIT_THRESHOLD);
        let mask = privacy && !self.closed && !external;
        let mut next = Change {
            hold: light.is_some()
                && (mask
                    || policy::should_hold_display_awake(u8::from(dim), lid, was, external, light)),
            ..Change::default()
        };
        if mask {
            self.target
                .get_or_insert_with(|| policy::privacy_restore_target(light, self.sample));
            if lit.is_some() {
                next.set = Some(0.0)
            }
        } else {
            if lid == Some(false) {
                if let Some(value) = lit {
                    self.sample = Some(value)
                }
                if self.target.is_some() && light.is_some() {
                    let restore = self.target.take();
                    if lit.is_none() {
                        next.set = restore
                    }
                    self.last_dim = None;
                }
            }
            if dim && light.is_some() {
                match policy::screen_dim_action(
                    lid,
                    was,
                    external,
                    light,
                    self.sample,
                    self.target.is_some(),
                    since(self.last_dim),
                ) {
                    ScreenDimAction::Zero { target } => {
                        self.target = Some(target);
                        next.set = Some(0.0);
                    }
                    ScreenDimAction::Rezero => next.set = Some(0.0),
                    ScreenDimAction::None | ScreenDimAction::Restore => {}
                }
            } else if policy::screen_sleep_due(lid, external, was, since(self.last_sleep)) {
                next.sleep = true;
                self.last_sleep = Some(now)
            }
        }
        if next.set == Some(0.0) {
            self.last_dim = Some(now)
        }
        next
    }
}

#[derive(Default)]
pub(super) struct Heartbeat {
    failures: u8,
    last_check: Option<Instant>,
}
impl Heartbeat {
    pub fn check_battery(&mut self, now: Instant) -> bool {
        if self
            .last_check
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(60))
        {
            return false;
        }
        self.last_check = Some(now);
        true
    }
    pub fn healthy(&mut self, ok: bool) -> bool {
        self.failures = if ok {
            0
        } else {
            self.failures.saturating_add(1)
        };
        self.failures < 5
    }
}
pub(super) fn drained(percent: u32, on_battery: bool) -> bool {
    on_battery && percent < 20
}

#[cfg(test)]
mod tests {
    use super::*;
    const OPEN: Screen = Screen {
        lid: Some(false),
        external: false,
        light: Some(0.73),
    };
    const CLOSED: Screen = Screen {
        lid: Some(true),
        external: false,
        light: Some(0.0),
    };
    #[test]
    fn stable_across_closed_read_failure_and_external_wake() {
        let t = Instant::now();
        let mut d = Display::default();
        assert_eq!(d.advance(OPEN, false, true, t), Change::default());
        assert_eq!(
            d.advance(CLOSED, false, true, t),
            Change {
                hold: true,
                set: Some(0.0),
                sleep: false
            }
        );
        let retrigger = Screen {
            lid: None,
            light: Some(0.55),
            ..CLOSED
        };
        assert_eq!(
            d.advance(retrigger, false, true, t + Duration::from_secs(4))
                .set,
            None
        );
        assert_eq!(
            d.advance(retrigger, false, true, t + Duration::from_secs(5))
                .set,
            Some(0.0)
        );
        assert_eq!(
            d.advance(
                Screen {
                    external: true,
                    ..CLOSED
                },
                false,
                true,
                t + Duration::from_secs(6)
            ),
            Change::default()
        );
        assert_eq!(
            d.advance(
                Screen {
                    light: Some(0.0),
                    ..OPEN
                },
                false,
                true,
                t + Duration::from_secs(7)
            )
            .set,
            Some(0.73)
        );
        assert!(d.target.is_none());
    }

    #[test]
    fn privacy_retains_original_and_respects_manual_relight() {
        let t = Instant::now();
        let mut d = Display::default();
        assert_eq!(
            d.advance(OPEN, true, false, t),
            Change {
                hold: true,
                set: Some(0.0),
                sleep: false
            }
        );
        assert_eq!(
            d.advance(
                Screen {
                    light: Some(0.8),
                    ..OPEN
                },
                true,
                false,
                t
            )
            .set,
            Some(0.0)
        );
        assert_eq!(d.target, Some(0.73));
        assert_eq!(d.advance(OPEN, false, false, t), Change::default());
        assert!(d.target.is_none());
        let dark = Screen {
            light: Some(0.0),
            ..OPEN
        };
        assert!(d.advance(dark, true, true, t).hold);
        assert_eq!(
            d.advance(
                Screen {
                    external: true,
                    ..dark
                },
                false,
                true,
                t
            )
            .set,
            Some(0.73)
        );
    }

    #[test]
    fn sleep_is_bounded_without_an_internal_backlight() {
        let t = Instant::now();
        let mut d = Display::default();
        let screen = Screen {
            light: None,
            ..CLOSED
        };
        assert!(d.advance(screen, false, true, t).sleep);
        assert!(
            !d.advance(screen, false, true, t + Duration::from_secs(4))
                .sleep
        );
        assert!(
            d.advance(screen, false, true, t + Duration::from_secs(5))
                .sleep
        );
        assert!(
            !d.advance(
                Screen {
                    external: true,
                    ..screen
                },
                false,
                true,
                t + Duration::from_secs(11)
            )
            .sleep
        );
    }

    #[test]
    fn battery_and_heartbeat_boundaries() {
        let t = Instant::now();
        let mut beat = Heartbeat::default();
        assert!(beat.check_battery(t));
        assert!(!beat.check_battery(t + Duration::from_secs(59)));
        assert!(beat.check_battery(t + Duration::from_secs(60)));
        assert!(drained(19, true));
        assert!(!drained(20, true));
        assert!(!drained(0, false));
        for _ in 0..4 {
            assert!(beat.healthy(false))
        }
        assert!(beat.healthy(true));
        for _ in 0..4 {
            assert!(beat.healthy(false))
        }
        assert!(!beat.healthy(false));
    }
}
