//! 开合盖、隐私屏和守护进程的约定由唤醒扩展维护。
use std::time::Duration;

/// 熄屏补熄节流间隔：合盖停留期间面板可能被通知等重新点亮，按此间隔
/// 复核补熄（`pmset displaysleepnow` 对已灭屏为幂等无操作）。
pub const RESLEEP_INTERVAL: Duration = Duration::from_secs(5);

/// 面板视为「亮」的归一化阈值（macOS 合盖首拍即把背光归零，活读常为 0，
/// 开盖期样本是恢复目标的可靠来源）。
pub const BRIGHTNESS_LIT_THRESHOLD: f32 = 0.02;

/// 零亮度残留（崩溃/强杀）或隐私屏无亮样本时的兜底恢复亮度。
pub const DEFAULT_RESTORE_BRIGHTNESS: f32 = 0.5;

/// 隐私屏恢复目标：当前亮读数优先（开盖瞬间），退最近一次开盖亮样本，
/// 都不可用时退安全默认值。隐私屏没有可见恢复入口，关闭时必须能把屏幕
/// 点回来，不能像 dim 边沿那样「无目标就不动」。
pub fn privacy_restore_target(brightness: Option<f32>, open_sample: Option<f32>) -> f32 {
    brightness
        .filter(|b| *b > BRIGHTNESS_LIT_THRESHOLD)
        .or(open_sample)
        .unwrap_or(DEFAULT_RESTORE_BRIGHTNESS)
}

/// 零亮度策略的动作决策（纯函数供单测）。
#[derive(Debug, PartialEq)]
pub enum ScreenDimAction {
    /// 合盖边沿：以 target 为恢复目标把背光归零（framebuffer 保持活跃，远程捕获流不断）
    Zero { target: f32 },
    /// 停留期被外部调亮：压回零（节流）
    Rezero,
    /// 开盖（或策略退出）：恢复保存的目标（调用方应在面板仍暗时才恢复）
    Restore,
    /// 本 tick 无动作
    None,
}

/// 零亮度策略决策：合盖 + 无外接时归零背光（恢复目标取活读亮值，开盖期
/// 样本兜底——合盖首拍活读常已归零）；开盖恢复；停留期被调亮则节流压回。
/// lid 读 None 按 `was_closed` 闭锁延续。外接在场恒不动（macOS 自管内屏）。
#[allow(clippy::too_many_arguments)]
pub fn screen_dim_action(
    lid_closed: Option<bool>,
    was_closed: bool,
    external: bool,
    brightness: Option<f32>,
    open_sample: Option<f32>,
    has_saved: bool,
    since_last_dim: Duration,
) -> ScreenDimAction {
    let closed_now = match lid_closed {
        Some(closed) => closed,
        None => was_closed,
    };
    if !closed_now {
        return if has_saved {
            ScreenDimAction::Restore
        } else {
            ScreenDimAction::None
        };
    }
    if external {
        return ScreenDimAction::None;
    }
    if !has_saved {
        // 边沿：恢复目标优先活读亮值，macOS 合盖首拍即归零则退开盖样本；
        // 两者皆无（从未采到亮值）不动，等开盖样本就绪后的下个边沿
        let target = brightness
            .filter(|b| *b > BRIGHTNESS_LIT_THRESHOLD)
            .or(open_sample);
        return match target {
            Some(t) => ScreenDimAction::Zero { target: t },
            None => ScreenDimAction::None,
        };
    }
    // 停留期：外部调亮（或压零失败）时节流重试
    if brightness
        .map(|b| b > BRIGHTNESS_LIT_THRESHOLD)
        .unwrap_or(false)
        && since_last_dim >= RESLEEP_INTERVAL
    {
        return ScreenDimAction::Rezero;
    }
    ScreenDimAction::None
}

/// 零亮度持有期间是否需要压住显示空闲睡眠（IOPMAssertion
/// `PreventUserIdleDisplaySleep`）。判据与 dim 熄屏路径一致：选 dim 策略、
/// 合盖（lid None 按 was_closed 闭锁延续）、无外接、亮度通道可用。开盖或
/// 外接在场立即释放——开盖是正常本地使用，显示空闲应照常睡。
pub fn should_hold_display_awake(
    policy: u8,
    lid_closed: Option<bool>,
    was_closed: bool,
    external: bool,
    brightness: Option<f32>,
) -> bool {
    policy == 1 && lid_closed.unwrap_or(was_closed) && !external && brightness.is_some()
}

/// 熄屏决策（纯函数供单测）：处于「合盖 + 无外接」时需要熄屏——进入该
/// 状态的边沿立即发，停留期经 ``RESLEEP_INTERVAL`` 节流补熄。lid 读 None
/// （AppleClamshellState 偶发 flutter）按 `was_closed` 闭锁延续既有判定，
/// 防 flutter 触发重复边沿。开盖恒不熄。
pub fn screen_sleep_due(
    lid_closed: Option<bool>,
    external: bool,
    was_closed: bool,
    since_last_sleep: Duration,
) -> bool {
    let closed_now = match lid_closed {
        Some(closed) => closed,
        None => was_closed,
    };
    closed_now && !external && (!was_closed || since_last_sleep >= RESLEEP_INTERVAL)
}

/// daemon 循环周期（秒）：与原 watchdog 同频，持有维持与 beat 过期检测的粒度。
pub const DAEMON_CYCLE_SECS: u64 = 2;

/// beat 过期阈值（秒）：app 心跳间隔 2s 的 5 周期余量（容忍 worker 短暂阻塞）。
/// app 死亡（退出/崩溃）后最迟 GRACE + 一个周期恢复默认睡眠；重启间隙短于
/// GRACE 则无缝续持。
pub const BEAT_GRACE_SECS: i64 = 10;

/// daemon 循环逻辑版本令牌：行为变更时递增。安装时校验解析后的完整配置。
pub const DAEMON_LOOP_VERSION: &str = "awake-loop-2";

/// 睡眠守护 daemon 的常驻 sh 循环体（launchd LaunchDaemon 托管，plist 内联、
/// 永不退出、KeepAlive 自愈）。每周期三分支，恢复路径全部**现实态判定**
///（`pmset -g` 实查）而非进程内存——`disablesleep` 是持久系统设置，daemon
/// 进程被替换（KeepAlive 重生 / 重启 RunAtLoad / 重装 bootout+bootstrap）后
/// 内存态归零，若按内存守卫恢复会漏写 0，留下无人持有的全局睡眠禁用：
///
/// - flag 在场 + beat 新鲜（mtime 距今 ≤ GRACE）→ 持有：每周期校验
///   `pmset -g` 的 SleepDisabled（实际输出为 `SleepDisabled\t\t1`，中间两个
///   tab，匹配须用 `.*` 桥接），失配即重写 1——覆盖置位边沿与外部清零自愈
///   （UU 远程会话建立、手动 `sudo pmset`；边沿式写入有实测事故：合盖防睡
///   无声丢失、系统按 Clamshell Sleep 入睡）。覆盖外部手动改动的代价被
///   接受：app 开关是用户意图的明确表达。置 HELD=1。
/// - flag 在场 + beat 过期 → app 已死（退出/崩溃）：rm flag，现实态为 1 才
///   写 0（崩溃安全，无落盘恢复债务），HELD=0。
/// - flag 缺席 → HELD 或首周期（FIRST）时现实态为 1 才写 0，随后空闲
///   （pmset 零 fork，仅 touch/sleep 周期开销）。HELD 只做「恢复一次」的
///   停止条件，避免多个电源管理服务互相干扰；FIRST
///   兜底「上一代进程持有中死亡 + flag 已被删」的孤儿 disablesleep——代价
///   是空闲首周期可能覆盖用户手工 `sudo pmset disablesleep 1`（接受，见上）。
///
/// 每周期 touch daemon 存活标记（app 侧安装验证与活性判定的唯一信号）。
/// beat age 以 `date +%s` − `stat -f %m` 计算：beat 缺失 → age 巨大 → 过期；
/// 时钟后跳 age 为负 → 判新鲜（安全方向）；时钟前跳 → 单周期伪释放，下周期
/// 自愈。launchd 环境无 PATH，全部外部命令绝对路径。
pub fn daemon_loop_script(flag: &str, beat: &str, daemon_beat: &str) -> String {
    let q = crate::platform::elevate::shell_quote;
    let fresh = "! /usr/bin/pmset -g | /usr/bin/grep -q 'SleepDisabled.*1'";
    let held = "/usr/bin/pmset -g | /usr/bin/grep -q 'SleepDisabled.*1'";
    format!(
        "HELD=0; FIRST=1; while :; do \
         if [ -f {flag} ]; then \
         AGE=$(( $(/bin/date +%s) - $(/usr/bin/stat -f %m {beat} 2>/dev/null || echo 0) )); \
         if [ ${{AGE:-999}} -le {grace} ]; then \
         if {fresh}; then /usr/bin/pmset -a disablesleep 1; fi; HELD=1; \
         else /bin/rm -f {flag}; \
         if {held}; then /usr/bin/pmset -a disablesleep 0; fi; HELD=0; fi; \
         elif [ \"$HELD\" -eq 1 ] || [ \"$FIRST\" -eq 1 ]; then \
         if {held}; then /usr/bin/pmset -a disablesleep 0; fi; HELD=0; fi; \
         FIRST=0; /usr/bin/touch -h {daemon_beat}; /bin/sleep {cycle}; done",
        flag = q(flag),
        beat = q(beat),
        daemon_beat = q(daemon_beat),
        fresh = fresh,
        held = held,
        grace = BEAT_GRACE_SECS,
        cycle = DAEMON_CYCLE_SECS,
    )
}

/// XML 五字符实体转义（plist `<string>` 内联脚本含双引号/`&` 等）。
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// 睡眠守护 daemon 的 LaunchDaemon plist。脚本经 `cat` 复制进安装件（不走
/// `do shell script`），只需 XML 转义。RunAtLoad + KeepAlive：开机常驻、
/// 崩溃自愈（ThrottleInterval 10 保持重生敏捷——循环设计为永不退出，仅异常
/// 死亡时生效）。LoopVersion 令牌供安装侧新鲜度判定（launchd 忽略未知键）。
pub fn awake_daemon_plist(label: &str, script: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
        <string>/bin/sh</string>
        <string>-c</string>
        <string>{script}</string>
    </array>
    <key>LoopVersion</key>
    <string>{version}</string>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>ThrottleInterval</key>
    <integer>10</integer>
</dict>
</plist>"#,
        label = label,
        script = xml_escape(script),
        version = DAEMON_LOOP_VERSION
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_loop_script_shape() {
        let cmd = daemon_loop_script(
            "/Users/x/Library/Application Support/a/awake.flag",
            "/Users/x/Library/Application Support/a/awake.beat",
            "/Users/x/Library/Application Support/a/awake.daemon-beat",
        );
        // 永真循环（launchd 托管常驻，永不退出）+ 现实态恢复的状态位
        assert!(cmd.starts_with("HELD=0; FIRST=1; while :; do "));
        // 路径含空格必须以单引号传入
        assert!(cmd.contains("-f '/Users/x/Library/Application Support/a/awake.flag'"));
        assert!(cmd.contains("stat -f %m '/Users/x/Library/Application Support/a/awake.beat'"));
        // beat age 计算 + GRACE 常量内嵌（缺失 → age 巨大 → 过期方向安全）
        assert!(cmd.contains("AGE=$(( $(/bin/date +%s) - $(/usr/bin/stat -f %m"));
        assert!(cmd.contains("|| echo 0) ));"));
        assert!(cmd.contains(&format!("[ ${{AGE:-999}} -le {BEAT_GRACE_SECS} ]")));
        // 持有：pmset -g 现实态校验（tab 桥接）失配即写 1（覆盖置位边沿与清零自愈）
        assert!(cmd.contains(
            "if ! /usr/bin/pmset -g | /usr/bin/grep -q 'SleepDisabled.*1'; then /usr/bin/pmset -a disablesleep 1; fi; HELD=1;"
        ));
        // beat 过期 → app 已死：清 flag + 现实态为 1 才恢复（进程被替换后也能收尾）
        assert!(cmd.contains("else /bin/rm -f"));
        assert!(cmd.contains(
            "if /usr/bin/pmset -g | /usr/bin/grep -q 'SleepDisabled.*1'; then /usr/bin/pmset -a disablesleep 0; fi; HELD=0; fi;"
        ));
        // flag 缺席：HELD 或首周期（FIRST 兜底进程替换的孤儿 disablesleep）恢复一次
        assert!(cmd.contains("elif [ \"$HELD\" -eq 1 ] || [ \"$FIRST\" -eq 1 ]; then"));
        assert!(cmd.contains("FIRST=0; /usr/bin/touch"));
        // daemon 存活标记 + 周期常量
        assert!(cmd.contains(
            "/usr/bin/touch -h '/Users/x/Library/Application Support/a/awake.daemon-beat';"
        ));
        assert!(cmd.contains(&format!("/bin/sleep {DAEMON_CYCLE_SECS}; done")));
        // launchd 无 PATH：全部外部命令绝对路径（裸 sleep/touch/rm/stat 不容出现）
        assert!(!cmd.contains(" sleep 2;") && !cmd.contains(" rm ") && !cmd.contains(" touch "));
    }

    #[test]
    fn xml_escape_covers_entity_chars() {
        assert_eq!(
            xml_escape("a&b<c>d\"e'f"),
            "a&amp;b&lt;c&gt;d&quot;e&apos;f"
        );
    }

    #[test]
    fn awake_daemon_plist_inlines_escaped_script() {
        let script = daemon_loop_script("/a/awake.flag", "/a/awake.beat", "/a/awake.daemon-beat");
        let plist = awake_daemon_plist("com.x.awake", &script);
        // launchd 形状：Label + 内联 sh -c + LoopVersion + RunAtLoad/KeepAlive/ThrottleInterval
        assert!(plist.contains("<string>com.x.awake</string>"));
        assert!(plist.contains("<string>/bin/sh</string>\n        <string>-c</string>"));
        assert!(plist.contains(&format!(
            "<key>LoopVersion</key>\n    <string>{DAEMON_LOOP_VERSION}</string>"
        )));
        assert!(plist.contains("<key>RunAtLoad</key>\n    <true/>"));
        assert!(plist.contains("<key>KeepAlive</key>\n    <true/>"));
        assert!(plist.contains("<key>ThrottleInterval</key>\n    <integer>10</integer>"));
        // 脚本中的双引号（HELD/FIRST 判等）必须转义为实体
        assert!(plist.contains("[ &quot;$HELD&quot; -eq 1 ]"));
        // 直接验证 & 转义：注入含 & 的探针脚本
        let probe = awake_daemon_plist("l", "a&b");
        assert!(probe.contains("<string>a&amp;b</string>"));
    }

    #[test]
    fn screen_sleep_decision_edges_and_throttle() {
        let long = RESLEEP_INTERVAL + Duration::from_secs(1);
        let short = RESLEEP_INTERVAL - Duration::from_secs(1);
        // 开盖恒不熄
        assert!(!screen_sleep_due(Some(false), false, false, long));
        assert!(!screen_sleep_due(Some(false), false, true, long));
        // 合盖 + 无外接：边沿立即熄
        assert!(screen_sleep_due(Some(true), false, false, long));
        // 停留期节流：窗口内不重发，到期补熄（防通知唤醒）
        assert!(!screen_sleep_due(Some(true), false, true, short));
        assert!(screen_sleep_due(Some(true), false, true, long));
        // 合盖 + 外接 = clamshell 正常用法，不熄
        assert!(!screen_sleep_due(Some(true), true, false, long));
        assert!(!screen_sleep_due(Some(true), true, true, long));
        // lid 读 None（AppleClamshellState flutter）：按闭锁延续，不产生伪边沿
        assert!(!screen_sleep_due(None, false, false, long));
        assert!(!screen_sleep_due(None, false, true, short));
        assert!(screen_sleep_due(None, false, true, long));
    }

    #[test]
    fn screen_dim_decision_lifecycle() {
        use ScreenDimAction as A;
        let long = RESLEEP_INTERVAL + Duration::from_secs(1);
        let short = RESLEEP_INTERVAL - Duration::from_secs(1);
        let lit = Some(0.5f32);
        let dark = Some(0.0f32);
        let no_sample: Option<f32> = None;

        // 开盖：无保存不动，有保存恢复
        assert_eq!(
            screen_dim_action(Some(false), false, false, lit, no_sample, false, long),
            A::None
        );
        assert_eq!(
            screen_dim_action(Some(false), true, false, dark, no_sample, true, short),
            A::Restore
        );

        // 合盖边沿：活读亮值即恢复目标；活读已归零则退开盖样本；两者皆无不动
        assert_eq!(
            screen_dim_action(Some(true), false, false, lit, no_sample, false, long),
            A::Zero { target: 0.5 }
        );
        assert_eq!(
            screen_dim_action(Some(true), false, false, dark, Some(0.7), false, long),
            A::Zero { target: 0.7 }
        );
        assert_eq!(
            screen_dim_action(Some(true), false, false, dark, no_sample, false, long),
            A::None
        );

        // 停留期：被调亮且过节流才压回；暗或窗口内不动
        assert_eq!(
            screen_dim_action(Some(true), true, false, lit, no_sample, true, long),
            A::Rezero
        );
        assert_eq!(
            screen_dim_action(Some(true), true, false, lit, no_sample, true, short),
            A::None
        );
        assert_eq!(
            screen_dim_action(Some(true), true, false, dark, no_sample, true, long),
            A::None
        );

        // 外接在场恒不动（macOS 自管内屏）；lid None 按闭锁延续
        assert_eq!(
            screen_dim_action(Some(true), false, true, lit, Some(0.5), false, long),
            A::None
        );
        assert_eq!(
            screen_dim_action(None, true, false, lit, no_sample, true, long),
            A::Rezero
        );
        assert_eq!(
            screen_dim_action(None, false, false, lit, no_sample, false, long),
            A::None
        );
    }

    #[test]
    fn privacy_restore_target_prefers_live_then_sample_then_default() {
        // 开盖瞬间活读亮值优先
        assert_eq!(privacy_restore_target(Some(0.8), Some(0.6)), 0.8);
        // 活读已归零（面板暗）时退回最近开盖样本
        assert_eq!(privacy_restore_target(Some(0.0), Some(0.6)), 0.6);
        assert_eq!(privacy_restore_target(None, Some(0.6)), 0.6);
        // 两者皆无：必须给安全默认值，否则关闭隐私屏会留在黑屏
        assert_eq!(
            privacy_restore_target(Some(0.0), None),
            DEFAULT_RESTORE_BRIGHTNESS
        );
        assert_eq!(
            privacy_restore_target(None, None),
            DEFAULT_RESTORE_BRIGHTNESS
        );
    }

    #[test]
    fn display_hold_only_in_active_dim_clamshell() {
        let lit = Some(0.5f32);
        // dim + 合盖 + 无外接 + 亮度可用 = 持有（压住 displaysleep 定时器）
        assert!(should_hold_display_awake(1, Some(true), false, false, lit));
        // lid None：按闭锁延续既有判定
        assert!(should_hold_display_awake(1, None, true, false, lit));
        // sleep 策略由 displaysleepnow 主动熄屏，不需要显示豁免
        assert!(!should_hold_display_awake(0, Some(true), false, false, lit));
        // 开盖 = 本地正常使用，显示空闲应照常睡
        assert!(!should_hold_display_awake(
            1,
            Some(false),
            false,
            false,
            lit
        ));
        assert!(!should_hold_display_awake(1, None, false, false, lit));
        // 外接在场交给 macOS 自管
        assert!(!should_hold_display_awake(1, Some(true), false, true, lit));
        // 亮度通道不可用 = 代码会退化 displaysleepnow，不能再压显示睡眠
        assert!(!should_hold_display_awake(
            1,
            Some(true),
            false,
            false,
            None
        ));
    }
}
