//! 唤醒会话的资源成对取得和释放。未开启时没有定时任务，不查询电池或显示器。
mod cycle;
mod daemon;
mod policy;

use crate::platform::{elevate, sleep};
use crate::runtime::{blocking, lock_or_recover, run, storage::atomic_write, ServiceResult};
use cycle::{Display, Heartbeat, Screen};
use daemon::Daemon;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeAction {
    Recover,
    Start,
    Stop,
    Hide,
    Reveal,
    Pulse,
}

#[derive(uniffi::Record, Debug)]
pub struct WakeStatus {
    pub enabled: bool,
    pub privacy: bool,
    pub issue: Option<String>,
}

#[derive(Default)]
struct Session {
    privacy: bool,
    display: Display,
    heartbeat: Heartbeat,
    activity: Option<sleep::ActivityHold>,
    hold: Option<sleep::DisplaySleepHold>,
}

#[derive(uniffi::Object)]
pub struct AwakeService {
    directory: PathBuf,
    daemon: Daemon,
    system: bool,
    session: Mutex<Option<Session>>,
}

#[uniffi::export]
impl AwakeService {
    #[uniffi::constructor]
    pub fn new(directory: String, system: bool) -> Self {
        let directory = PathBuf::from(directory);
        let system = system && !cfg!(feature = "fixtures");
        let id = if system {
            "com.litiantao.voidnix"
        } else {
            "com.litiantao.voidnix.native"
        };
        Self {
            daemon: Daemon::new(directory.clone(), id),
            directory,
            system,
            session: Mutex::default(),
        }
    }

    pub async fn apply(
        self: Arc<Self>,
        action: WakeAction,
        dim: bool,
    ) -> ServiceResult<WakeStatus> {
        if action == WakeAction::Start && self.system && lock_or_recover(&self.session).is_none() {
            let service = self.clone();
            run(async move {
                service
                    .daemon
                    .ensure(|cmd| async move { elevate::execute(&cmd).await })
                    .await
            })
            .await?;
        }
        blocking(move || objc2::rc::autoreleasepool(|_| self.advance(action, dim))).await
    }
}

impl AwakeService {
    fn advance(&self, action: WakeAction, dim: bool) -> Result<WakeStatus, String> {
        let mut slot = lock_or_recover(&self.session);
        match action {
            WakeAction::Recover if slot.is_none() => {
                self.daemon.remove_flag();
                self.restore(None);
            }
            WakeAction::Start if slot.is_none() => {
                std::fs::create_dir_all(&self.directory).map_err(|e| e.to_string())?;
                self.daemon.touch_beat()?;
                self.daemon.write_flag()?;
                *slot = Some(Session {
                    activity: if self.system {
                        sleep::begin_activity_hold()
                    } else {
                        None
                    },
                    ..Default::default()
                })
            }
            WakeAction::Stop => self.close(slot.take()),
            WakeAction::Hide if slot.is_none() => return Err("请先开启「保持系统唤醒」".into()),
            _ => {}
        }
        let mut issue = None;
        if let Some(state) = slot.as_mut() {
            let now = Instant::now();
            if action == WakeAction::Pulse {
                let ok = self.daemon.touch_beat().is_ok()
                    && (self.daemon.flag_exists()
                        || (self.daemon.alive() && self.daemon.write_flag().is_ok()));
                if !state.heartbeat.healthy(ok) {
                    issue = Some("唤醒心跳连续失败，已关闭".to_owned());
                }
            }
            if self.system
                && state.heartbeat.check_battery(now)
                && sleep::read_battery_status()
                    .is_some_and(|b| cycle::drained(b.percent, b.on_battery))
            {
                issue = Some("电量低于 20%，已关闭唤醒".to_owned());
            }
            if issue.is_some() {
                self.close(slot.take());
            } else if self.system {
                let screen = Screen {
                    lid: sleep::lid_is_closed(),
                    external: sleep::has_external_display(),
                    light: sleep::builtin_brightness(),
                };
                issue = self.screen(state, action, screen, dim, now)?;
            } else {
                state.privacy = privacy(state.privacy, action, false, true)?;
            }
        }
        Ok(WakeStatus {
            enabled: slot.is_some(),
            privacy: slot.as_ref().is_some_and(|s| s.privacy),
            issue,
        })
    }

    fn screen(
        &self,
        state: &mut Session,
        action: WakeAction,
        screen: Screen,
        dim: bool,
        now: Instant,
    ) -> Result<Option<String>, String> {
        let was_private = state.privacy;
        state.privacy = privacy(
            state.privacy,
            action,
            screen.external,
            screen.light.is_some(),
        )?;
        let mut issue =
            (was_private && screen.external).then(|| "检测到外接显示器，零亮度已关闭".to_owned());
        let target = state.display.target;
        let change = state.display.advance(screen, state.privacy, dim, now);
        if change.hold {
            if state.hold.is_none() {
                state.hold = sleep::DisplaySleepHold::acquire()
            }
        } else {
            state.hold = None
        }
        if let Some(value) = change.set {
            // 确认可恢复后才归零。崩溃后只处理自己留下的恢复记录。
            if value == 0.0 && state.display.target != target {
                let backup = state
                    .display
                    .target
                    .unwrap_or(policy::DEFAULT_RESTORE_BRIGHTNESS);
                if let Err(error) = atomic_write(&self.saved(), &backup.to_string()) {
                    state.privacy = false;
                    state.display.target = target;
                    state.hold = None;
                    return Ok(Some(error));
                }
            }
            if !sleep::set_builtin_brightness(value) {
                state.privacy = false;
                state.hold = None;
                if value > 0.0 {
                    state.display.target = Some(value)
                }
                issue = Some("无法调整内置屏幕亮度".into());
            }
        }
        if target.is_some() && state.display.target.is_none() {
            let _ = std::fs::remove_file(self.saved());
        }
        if change.sleep {
            sleep::sleep_displays_now()
        }
        Ok(issue)
    }

    fn saved(&self) -> PathBuf {
        self.directory.join("restore-brightness")
    }
    fn restore(&self, target: Option<f32>) {
        if !self.system {
            return;
        }
        let path = self.saved();
        if path.is_symlink() {
            return;
        }
        let saved = target.or_else(|| std::fs::read_to_string(&path).ok()?.parse::<f32>().ok());
        if let Some(value) = saved.filter(|x| *x > policy::BRIGHTNESS_LIT_THRESHOLD && *x <= 1.0) {
            if sleep::builtin_brightness().is_some_and(|v| {
                v > policy::BRIGHTNESS_LIT_THRESHOLD || sleep::set_builtin_brightness(value)
            }) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    fn close(&self, state: Option<Session>) {
        self.daemon.remove_flag();
        if let Some(state) = state {
            self.restore(state.display.target);
            drop(state.hold);
            if let Some(activity) = state.activity {
                activity.end()
            }
        }
    }
}

impl Drop for AwakeService {
    fn drop(&mut self) {
        let state = lock_or_recover(&self.session).take();
        if state.is_some() {
            self.close(state)
        }
    }
}

fn privacy(
    current: bool,
    action: WakeAction,
    external: bool,
    internal: bool,
) -> Result<bool, String> {
    match action {
        WakeAction::Hide if external => Err("检测到外接显示器，零亮度模式无法遮挡外接屏".into()),
        WakeAction::Hide if !internal => Err("当前没有可控制的内置显示器".into()),
        WakeAction::Hide => Ok(true),
        WakeAction::Reveal => Ok(false),
        _ => Ok(current && !external),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_display_interrupts_privacy() {
        assert!(privacy(false, WakeAction::Hide, true, true).is_err());
        assert!(privacy(false, WakeAction::Hide, false, false).is_err());
        assert!(!privacy(true, WakeAction::Pulse, true, true).unwrap());
        assert!(privacy(false, WakeAction::Hide, false, true).unwrap());
    }
    #[test]
    fn temporary_session_releases_intent_on_failure_and_drop() {
        let tmp = tempfile::tempdir().unwrap();
        let service = AwakeService::new(tmp.path().to_string_lossy().into_owned(), false);
        let run = |action| service.advance(action, true);
        assert!(run(WakeAction::Hide).is_err());
        assert!(run(WakeAction::Start).unwrap().enabled);
        assert!(run(WakeAction::Hide).unwrap().privacy);
        assert!(run(WakeAction::Pulse).unwrap().privacy);
        service.daemon.remove_flag();
        for _ in 0..4 {
            assert!(run(WakeAction::Pulse).unwrap().enabled)
        }
        let result = run(WakeAction::Pulse).unwrap();
        assert!(!result.enabled && !result.privacy && result.issue.is_some());
        assert!(run(WakeAction::Start).unwrap().enabled);
        drop(service);
        assert!(!tmp.path().join("awake.flag").exists());
    }
}
