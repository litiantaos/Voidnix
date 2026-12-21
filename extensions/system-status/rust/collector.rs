//! 按面板生命周期分配完整采样器。下拉菜单只持有 CPU、内存和温度所需的资源。
use crate::runtime::lock_or_recover;
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Instant;
use sysinfo::{
    Components, DiskKind, Disks, Networks, ProcessRefreshKind, ProcessesToUpdate, System,
};

#[derive(uniffi::Object)]
pub struct StatusMeter {
    sys: Mutex<System>,
    components: Mutex<Components>,
}

impl StatusMeter {
    pub(super) fn new() -> Result<Self, String> {
        let mut sys = System::new().map_err(|e| e.to_string())?;
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let components = Components::new_with_refreshed_list().map_err(|e| e.to_string())?;
        Ok(Self {
            sys: Mutex::new(sys),
            components: Mutex::new(components),
        })
    }
    pub(super) fn temperature(&self) -> Option<f32> {
        let mut comps = lock_or_recover(&self.components);
        comps.refresh(false);
        let sensors: Vec<(&str, Option<f32>)> =
            comps.iter().map(|c| (c.label(), c.temperature())).collect();
        pick_cpu_temp(&sensors)
    }
    pub(super) fn line(&self, temp: Option<f32>) -> String {
        let mut sys = lock_or_recover(&self.sys);
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        format_status_line(
            sys.global_cpu_usage(),
            sys.used_memory(),
            sys.total_memory(),
            temp,
        )
    }
}

#[derive(uniffi::Object)]
pub struct SystemProbe {
    pub(super) meter: StatusMeter,
    disks: Mutex<Disks>,
    networks: Mutex<Networks>,
    net_stats: Mutex<NetStats>,
}
#[derive(Default)]
struct NetStats {
    last_time: Option<Instant>,
    last_rx: u64,
    last_tx: u64,
}

// ── 静态信息（一次性）──

#[derive(uniffi::Record)]
pub struct DiskStaticInfo {
    pub name: String,
    pub mount_point: String,
    pub fs_type: String,
    /// SSD / HDD / Unknown
    pub kind: String,
    pub removable: bool,
    pub total: u64,
}

#[derive(uniffi::Record)]
pub struct SystemStaticInfo {
    pub hostname: String,
    pub os_name: String,
    pub os_version: String,
    pub model: String,
    pub cpu_model: String,
    pub cpu_cores: u32,
    pub gpu_model: String,
    pub gpu_cores: Option<u32>,
    pub total_memory: u64,
    pub disks: Vec<DiskStaticInfo>,
}

// ── 实时快照（每 2s 轮询）──

#[derive(uniffi::Record)]
pub struct DiskUsageInfo {
    pub name: String,
    pub mount_point: String,
    /// SSD / HDD / Unknown
    pub kind: String,
    pub removable: bool,
    pub used: u64,
    pub total: u64,
}

#[derive(uniffi::Record)]
pub struct ProcessUsage {
    pub name: String,
    pub cpu: f32,
    pub memory: u64,
}

#[derive(uniffi::Record)]
pub struct BatteryInfo {
    pub level: u8,
    pub state: String,
    pub cycles: Option<u32>,
    pub health: Option<u8>,
    pub time_to_empty: Option<i32>,
    /// 充满剩余分钟（仅充电中有意义）
    pub time_to_full: Option<i32>,
    /// 适配器额定功率（W）
    pub adapter_watts: Option<u32>,
    pub temperature: Option<f32>,
}

#[derive(uniffi::Record)]
pub struct SystemSnapshot {
    pub cpu_usage: f32,
    pub cpu_cores_usage: Vec<f32>,
    pub cpu_temp: Option<f32>,
    pub used_memory: u64,
    pub available_memory: u64,
    pub total_memory: u64,
    pub used_swap: u64,
    pub total_swap: u64,
    /// 1 / 5 / 15 分钟负载均值
    pub load_one: f64,
    pub load_five: f64,
    pub load_fifteen: f64,
    /// nominal / fair / serious / critical
    pub thermal: String,
    pub low_power_mode: bool,
    pub disks_usage: Vec<DiskUsageInfo>,
    pub battery: Option<BatteryInfo>,
    pub net_up: f64,
    pub net_down: f64,
    pub local_ip: String,
    pub uptime: u64,
    pub processes: Vec<ProcessUsage>,
}

fn disk_kind_label(kind: DiskKind) -> String {
    match kind {
        DiskKind::SSD => "SSD".into(),
        DiskKind::HDD => "HDD".into(),
        _ => "Unknown".into(),
    }
}

impl SystemProbe {
    pub(super) fn new() -> Result<Self, String> {
        let meter = StatusMeter::new()?;
        let disks = Disks::new_with_refreshed_list().map_err(|e| e.to_string())?;
        let networks = Networks::new_with_refreshed_list().map_err(|e| e.to_string())?;
        Ok(Self {
            meter,
            disks: Mutex::new(disks),
            networks: Mutex::new(networks),
            net_stats: Mutex::default(),
        })
    }

    pub(super) fn prime(&self) {
        lock_or_recover(&self.meter.sys).refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            process_refresh_kind(),
        );
    }

    pub(super) fn hardware(&self) -> SystemStaticInfo {
        let (model, cpu_model, cpu_cores, total_memory, disks_info) = {
            let sys = lock_or_recover(&self.meter.sys);
            let disks = lock_or_recover(&self.disks);

            let model = sysctl_hw_model().unwrap_or_default();
            let cpu = sys.cpus().first();
            let cpu_model = cpu.map(|c| c.brand().to_string()).unwrap_or_default();
            let cpu_cores = System::physical_core_count().unwrap_or_else(|_| sys.cpus().len());

            // 磁盘去重：APFS 下同名卷 + /System/Volumes/ 系统数据卷会造成重复
            let mut seen: HashSet<String> = HashSet::new();
            let disks_info = disks
                .iter()
                .filter_map(|d| {
                    let name = d.name().to_string_lossy().into_owned();
                    let mount_point = d.mount_point().to_string_lossy().into_owned();
                    if mount_point.starts_with("/System/Volumes/") {
                        return None;
                    }
                    if !seen.insert(name.clone()) {
                        return None;
                    }
                    Some(DiskStaticInfo {
                        name,
                        mount_point,
                        fs_type: d.file_system().to_string_lossy().into_owned(),
                        kind: disk_kind_label(d.kind()),
                        removable: d.is_removable(),
                        total: d.total_space(),
                    })
                })
                .collect();

            (model, cpu_model, cpu_cores, sys.total_memory(), disks_info)
        };

        static GPU: std::sync::OnceLock<(String, Option<u32>)> = std::sync::OnceLock::new();
        let (gpu_model, gpu_cores) = GPU.get_or_init(read_gpu).clone();
        SystemStaticInfo {
            hostname: System::host_name().unwrap_or_default(),
            os_name: System::name().unwrap_or_default(),
            os_version: System::os_version().unwrap_or_default(),
            model,
            cpu_model,
            cpu_cores: cpu_cores as u32,
            gpu_model,
            gpu_cores,
            total_memory,
            disks: disks_info,
        }
    }

    pub(super) fn current(&self) -> SystemSnapshot {
        let mut sys = lock_or_recover(&self.meter.sys);
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh_kind());

        let cpu_usage = sys.global_cpu_usage();
        let cpu_cores_usage = sys.cpus().iter().map(|c| c.usage()).collect();

        // CPU 温度：跨平台传感器选择（Intel 含 cpu 标签 / Apple Silicon PMU tdie 族）
        let cpu_temp = self.meter.temperature();

        // 磁盘（跳过 APFS 系统数据卷 + 按 name 去重）
        let disks_usage = {
            let mut disks = lock_or_recover(&self.disks);
            disks.refresh(false);
            let mut seen: HashSet<String> = HashSet::new();
            disks
                .iter()
                .filter_map(|d| {
                    let name = d.name().to_string_lossy().into_owned();
                    let mount_point = d.mount_point().to_string_lossy().into_owned();
                    if mount_point.starts_with("/System/Volumes/") {
                        return None;
                    }
                    if !seen.insert(name.clone()) {
                        return None;
                    }
                    Some(DiskUsageInfo {
                        name,
                        mount_point,
                        kind: disk_kind_label(d.kind()),
                        removable: d.is_removable(),
                        used: d.total_space().saturating_sub(d.available_space()),
                        total: d.total_space(),
                    })
                })
                .collect()
        };

        // 网络速率：基于上次采样的字节差值 / 时间
        // refresh(true)（全量对账）而非 refresh(false)：后者只更新已有条目，捕获不到接口增删（TUN/VPN 启停、Wi-Fi 切换）
        let (net_up, net_down) = {
            let mut nets = lock_or_recover(&self.networks);
            nets.refresh(true);
            let cur_rx: u64 = nets.values().map(|n| n.total_received()).sum();
            let cur_tx: u64 = nets.values().map(|n| n.total_transmitted()).sum();
            let mut stats = lock_or_recover(&self.net_stats);
            let (up, down) = if let Some(last_t) = stats.last_time {
                let elapsed = last_t.elapsed().as_secs_f64().max(0.1);
                (
                    ((cur_tx as f64 - stats.last_tx as f64) / elapsed).max(0.0),
                    ((cur_rx as f64 - stats.last_rx as f64) / elapsed).max(0.0),
                )
            } else {
                (0.0, 0.0)
            };
            stats.last_time = Some(Instant::now());
            stats.last_rx = cur_rx;
            stats.last_tx = cur_tx;
            (up, down)
        };

        // 只为最终显示的三个进程分配字符串，避免为每个进程排序和复制名称。
        let mut leaders = [None; 3];
        for process in sys.processes().values() {
            if let Some(slot) = leaders.iter().position(|p: &Option<&sysinfo::Process>| {
                p.is_none_or(|other| process.cpu_usage() > other.cpu_usage())
            }) {
                leaders[slot..].rotate_right(1);
                leaders[slot] = Some(process);
            }
        }
        let processes = leaders
            .into_iter()
            .flatten()
            .map(|p| ProcessUsage {
                name: p.name().to_string_lossy().into_owned(),
                cpu: p.cpu_usage(),
                memory: p.memory(),
            })
            .collect();

        let load = System::load_average().unwrap_or_default();
        let (thermal, low_power_mode) = read_thermal();

        SystemSnapshot {
            cpu_usage,
            cpu_cores_usage,
            cpu_temp,
            used_memory: sys.used_memory(),
            available_memory: sys.available_memory(),
            total_memory: sys.total_memory(),
            used_swap: sys.used_swap(),
            total_swap: sys.total_swap(),
            load_one: load.one,
            load_five: load.five,
            load_fifteen: load.fifteen,
            thermal,
            low_power_mode,
            disks_usage,
            battery: read_battery(),
            net_up,
            net_down,
            local_ip: local_ip(),
            uptime: System::uptime().unwrap_or_default(),
            processes,
        }
    }
}
/// 精简进程刷新策略：只拉 cpu + memory（UI 仅消费 Top 3 的 name/cpu/memory）。
/// 默认 refresh_processes 额外拉 disk_usage（I/O 开销）+ exe 路径，纯属浪费。
fn process_refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing().with_cpu().with_memory()
}

/// `sysctl -n hw.model` → 机型代码（如 "MacBookPro18,4"），前端映射为友好名。
fn sysctl_hw_model() -> Option<String> {
    std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "hw.model"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// `system_profiler SPDisplaysDataType -json` → GPU 型号 + 核数。取首个 GPU。
fn read_gpu() -> (String, Option<u32>) {
    let out = std::process::Command::new("/usr/sbin/system_profiler")
        .args(["SPDisplaysDataType", "-json"])
        .output();
    let Ok(out) = out else {
        return (String::new(), None);
    };
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return (String::new(), None);
    };
    if let Some(arr) = json["SPDisplaysDataType"].as_array() {
        for gpu in arr {
            let model = gpu["sppci_model"]
                .as_str()
                .or_else(|| gpu["_name"].as_str())
                .unwrap_or("")
                .to_string();
            let cores = gpu["sppci_cores"]
                .as_str()
                .and_then(|s| s.parse::<u32>().ok())
                .or_else(|| gpu["sppci_cores"].as_u64().map(|n| n as u32));
            if !model.is_empty() || cores.is_some() {
                return (model, cores);
            }
        }
    }
    (String::new(), None)
}

/// `ioreg -rc AppleSmartBattery` 解析电池信息。无电池（台式机）返回 None。
fn read_battery() -> Option<BatteryInfo> {
    let output = std::process::Command::new("/usr/sbin/ioreg")
        .args(["-rc", "AppleSmartBattery"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    if text.trim().is_empty() {
        return None;
    }

    let mut current = None;
    let mut max_cap = None;
    let mut design_cap = None;
    let mut cycles = None;
    let mut is_charging = None;
    let mut external = None;
    let mut fully_charged = None;
    let mut time_to_empty = None;
    let mut time_to_full = None;
    let mut adapter_watts = None;
    let mut temperature = None;

    for line in text.lines() {
        let line = line.trim();
        if let Some(v) = parse_ioreg_int(line, "\"CurrentCapacity\"") {
            current = Some(v);
        }
        if let Some(v) = parse_ioreg_int(line, "\"AppleRawMaxCapacity\"") {
            max_cap = Some(v);
        }
        if let Some(v) = parse_ioreg_int(line, "\"DesignCapacity\"") {
            design_cap = Some(v);
        }
        if let Some(v) = parse_ioreg_int(line, "\"CycleCount\"") {
            cycles = Some(v);
        }
        if let Some(v) = parse_ioreg_bool(line, "\"IsCharging\"") {
            is_charging = Some(v);
        }
        if let Some(v) = parse_ioreg_bool(line, "\"ExternalConnected\"") {
            external = Some(v);
        }
        if let Some(v) = parse_ioreg_bool(line, "\"FullyCharged\"") {
            fully_charged = Some(v);
        }
        // 剩余使用时间（分钟），充电时为 65535（无意义）
        if let Some(v) = parse_ioreg_int(line, "\"InstantTimeToEmpty\"") {
            if v > 0 && v < 65535 {
                time_to_empty = Some(v as i32);
            }
        }
        // 充满剩余时间：优先 Instant，回退 Avg
        if let Some(v) = parse_ioreg_int(line, "\"InstantTimeToFull\"") {
            if v > 0 && v < 65535 {
                time_to_full = Some(v as i32);
            }
        } else if time_to_full.is_none() {
            if let Some(v) = parse_ioreg_int(line, "\"AvgTimeToFull\"") {
                if v > 0 && v < 65535 {
                    time_to_full = Some(v as i32);
                }
            }
        }
        // 适配器瓦数（嵌在 AdapterDetails 字典里）
        if line.contains("\"AdapterDetails\"") || line.contains("\"AppleRawAdapterDetails\"") {
            if let Some(v) = parse_ioreg_dict_int(line, "\"Watts\"") {
                if v > 0 && v < 1000 {
                    adapter_watts = Some(v as u32);
                }
            }
        }
        // 电池温度（单位 100×°C，如 3000 = 30.0°C）；键精确匹配避免命中 TemperatureSamples
        if let Some(v) = parse_ioreg_int(line, "\"Temperature\"") {
            temperature = Some(v as f32 / 100.0);
        }
    }

    let level = current?;
    let level = level.min(100) as u8;

    let state = if fully_charged == Some(true) || (external == Some(true) && level >= 100) {
        "full"
    } else if is_charging == Some(true) || external == Some(true) {
        "charging"
    } else {
        "discharging"
    }
    .to_string();

    // 仅放电显示剩余；仅充电显示充满；未接电源清空适配器瓦数
    let time_to_empty = if state == "discharging" {
        time_to_empty
    } else {
        None
    };
    let time_to_full = if state == "charging" {
        time_to_full
    } else {
        None
    };
    let adapter_watts = if external == Some(true) {
        adapter_watts
    } else {
        None
    };

    let health = match (max_cap, design_cap) {
        (Some(m), Some(d)) if d > 0 => {
            Some(((m as f64 / d as f64) * 100.0).round().min(100.0) as u8)
        }
        _ => None,
    };

    Some(BatteryInfo {
        level,
        state,
        cycles: cycles.filter(|&c| c > 0).map(|c| c as u32),
        health,
        time_to_empty,
        time_to_full,
        adapter_watts,
        temperature: temperature.filter(|t| *t > 0.0 && *t < 100.0),
    })
}

/// NSProcessInfo.thermalState + isLowPowerModeEnabled（无 root、无子进程）。
fn read_thermal() -> (String, bool) {
    use objc2_foundation::{NSProcessInfo, NSProcessInfoThermalState};
    let info = NSProcessInfo::processInfo();
    let thermal = match info.thermalState() {
        NSProcessInfoThermalState::Nominal => "nominal",
        NSProcessInfoThermalState::Fair => "fair",
        NSProcessInfoThermalState::Serious => "serious",
        NSProcessInfoThermalState::Critical => "critical",
        _ => "nominal",
    };
    (thermal.into(), info.isLowPowerModeEnabled())
}

/// 精确匹配 ioreg 键（`key` 后必须是 `=`，避免 `"Temperature"` 命中 `TemperatureSamples`）。
fn parse_ioreg_int(line: &str, key: &str) -> Option<u64> {
    let mut search = line;
    while let Some(pos) = search.find(key) {
        let after_key = &search[pos + key.len()..];
        let trimmed = after_key.trim_start();
        if let Some(rest) = trimmed.strip_prefix('=') {
            let token = rest
                .trim_start()
                .split(|c: char| c == ',' || c == '}' || c == ')' || c.is_whitespace())
                .next()?;
            return token.parse::<u64>().ok();
        }
        search = &search[pos + key.len()..];
    }
    None
}

/// 从 ioreg 字典行内解析嵌套键值（如 AdapterDetails 内的 "Watts"=65）。
fn parse_ioreg_dict_int(line: &str, key: &str) -> Option<u64> {
    parse_ioreg_int(line, key)
}

fn parse_ioreg_bool(line: &str, key: &str) -> Option<bool> {
    let mut search = line;
    while let Some(pos) = search.find(key) {
        let after_key = &search[pos + key.len()..];
        let trimmed = after_key.trim_start();
        if let Some(rest) = trimmed.strip_prefix('=') {
            let token = rest
                .trim_start()
                .split(|c: char| c == ',' || c == '}' || c == ')' || c.is_whitespace())
                .next()?;
            return match token {
                "Yes" | "true" => Some(true),
                "No" | "false" => Some(false),
                _ => None,
            };
        }
        search = &search[pos + key.len()..];
    }
    None
}

/// 内网 IP：UDP "连接" 外网地址拿出口接口的本地 IP（不发实际数据包）。
fn local_ip() -> String {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("8.8.8.8:80").and_then(|_| s.local_addr()))
        .map(|addr| addr.ip().to_string())
        .unwrap_or_default()
}

/// CPU 温度传感器选择（标签跨平台形态不同）：Intel 命中 label 含 cpu 的传感器
/// （sysinfo 映射 SMC 键为 PECI CPU / CPU Proximity）；Apple Silicon 无 cpu 标签，
/// IOHID 温度传感器为 PMU tdie*（SoC 各 die 温度，随负载爬升）。两类各取族内
/// 最大值（最热 die 最能代表负载），cpu 标签优先命中。
fn pick_cpu_temp(sensors: &[(&str, Option<f32>)]) -> Option<f32> {
    fn max_valid(sensors: &[(&str, Option<f32>)], matched: impl Fn(&str) -> bool) -> Option<f32> {
        sensors
            .iter()
            .filter(|(label, t)| {
                matched(&label.to_lowercase()) && t.is_some_and(|v| v > 0.0 && v < 200.0)
            })
            .filter_map(|(_, t)| *t)
            .fold(None, |acc: Option<f32>, t| {
                Some(acc.map_or(t, |a| a.max(t)))
            })
    }
    max_valid(sensors, |l| l.contains("cpu"))
        .or_else(|| max_valid(sensors, |l| l.starts_with("pmu tdie")))
}

/// 下拉菜单状态行（单个可点击项）：「CPU 12% · 内存 44% · 49°C」。
/// 百分比两项带标识表意（纯数值表意不明），温度靠 °C 单位自表意省标签。
/// 温度缺失时省略温度段。
fn format_status_line(cpu: f32, mem_used: u64, mem_total: u64, temp: Option<f32>) -> String {
    let mut parts = vec![format!("CPU {cpu:.0}%")];
    if mem_total > 0 {
        parts.push(format!(
            "内存 {:.0}%",
            mem_used as f64 / mem_total as f64 * 100.0
        ));
    }
    if let Some(t) = temp {
        parts.push(format!("{t:.0}°C"));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::{format_status_line, pick_cpu_temp};

    #[test]
    fn status_line_full_metrics() {
        let s = format_status_line(12.4, 7_000_000_000, 16_000_000_000, Some(48.6));
        assert_eq!(s, "CPU 12% · 内存 44% · 49°C");
    }

    #[test]
    fn status_line_without_temp() {
        let s = format_status_line(8.0, 8_000_000_000, 16_000_000_000, None);
        assert_eq!(s, "CPU 8% · 内存 50%");
    }

    #[test]
    fn status_line_zero_mem_total_skips_mem() {
        let s = format_status_line(3.0, 0, 0, None);
        assert_eq!(s, "CPU 3%");
    }

    #[test]
    fn picks_max_among_cpu_labels_on_intel() {
        let sensors = [
            ("PECI CPU", Some(55.0)),
            ("CPU Proximity", Some(50.0)),
            ("GPU", Some(60.0)),
        ];
        assert_eq!(pick_cpu_temp(&sensors), Some(55.0));
    }

    #[test]
    fn picks_pmu_tdie_max_on_apple_silicon() {
        let sensors = [
            ("PMU tdie1", Some(43.8)),
            ("PMU tdie10", Some(44.2)),
            ("gas gauge battery", Some(34.9)),
            ("NAND CH0 temp", Some(36.0)),
        ];
        assert_eq!(pick_cpu_temp(&sensors), Some(44.2));
    }

    #[test]
    fn cpu_label_preferred_over_tdie() {
        let sensors = [("PMU tdie1", Some(44.0)), ("CPU Proximity", Some(41.0))];
        assert_eq!(pick_cpu_temp(&sensors), Some(41.0));
    }

    #[test]
    fn filters_invalid_and_none() {
        let sensors = [
            ("PMU tdie1", Some(0.0)),
            ("PMU tdie2", Some(250.0)),
            ("PMU tdie3", None),
            ("als-temp", None),
        ];
        assert_eq!(pick_cpu_temp(&sensors), None);
    }

    #[test]
    fn none_when_no_match() {
        let sensors = [("NAND CH0 temp", Some(36.0))];
        assert_eq!(pick_cpu_temp(&sensors), None);
    }
}
