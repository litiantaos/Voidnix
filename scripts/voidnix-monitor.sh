#!/bin/bash
# 仅在正式宿主运行时采样。launchd 的调用频率由安装脚本设置。
set -uo pipefail
export LC_ALL=C
umask 077

KEEP_DAYS=30
CPU_THRESHOLD=80
STACK_SECONDS=2
STACK_COOLDOWN=300

ID=$(plutil -extract identifier raw "$(dirname "$0")/../assets/release.json") || exit 1
[[ "$ID" =~ ^[a-z0-9-]+(\.[a-z0-9-]+)+$ ]] || exit 1
BIN_DIR="/Applications/Voidnix.app/Contents/MacOS"
DATA_DIR="$HOME/Library/Application Support/$ID"
LOG_DIR="$HOME/Library/Logs/Voidnix"
TODAY=$(date '+%Y-%m-%d')
LOG="$LOG_DIR/monitor-$TODAY.log"

log_directory() {
  mkdir -p "$1" && [[ -O "$1" && ! -L "$1" ]]
}

log_target() {
  [[ ! -L "$1" && ( ! -e "$1" || ( -f "$1" && -O "$1" && $(stat -f %l "$1") == 1 ) ) ]]
}

log_directory "$LOG_DIR" || exit 1
find "$LOG_DIR" -type f -name "monitor-*.log" -mtime "+$KEEP_DAYS" -delete 2>/dev/null

# 同一份 ps 快照按可执行文件的完整路径归类。只看 comm，不读取参数。
# 扩展和随包工具可能由其他进程启动，只有僵尸进程按父 PID 统计。
snapshot=$(ps -A -o pid=,ppid=,state=,rss=,%cpu=,vsz=,comm= | awk \
  -v bundle="$BIN_DIR/" -v extensions="$DATA_DIR/extensions/" \
  -v proxy="/Library/PrivilegedHelperTools/$ID.mihomo" '
  $3 ~ /^Z/ { zombies[$2]++; next }
  NF < 7 || $1 !~ /^[0-9]+$/ || $5 !~ /^[0-9]+([.][0-9]+)?$/ { next }
  {
    path = $0
    sub(/^([[:space:]]*[^[:space:]]+){6}[[:space:]]+/, "", path)
    if (path == bundle "NativeLauncher") {
      if (!pid) { pid = $1; cpu = $5 }
      next
    }
    if ($4 !~ /^[0-9]+$/ || $6 !~ /^[0-9]+$/) next
    if (path == proxy) {
      key = "proxy/mihomo"
    } else if (index(path, bundle) == 1) {
      bin = substr(path, length(bundle) + 1)
      if (bin !~ /^(VisionReader|Foreground|Updater|zsh-autosuggestions)$/) next
      key = "app/" bin
    } else if (index(path, extensions) == 1) {
      rest = substr(path, length(extensions) + 1)
      count = split(rest, parts, "/")
      if (count < 2 || parts[1] !~ /^[a-z][a-z0-9]*(-[a-z0-9]+)*$/) next
      if (rest ~ /\/([.]|[.][.])(\/|$)/ || parts[count] !~ /^[A-Za-z0-9._ -]+$/) next
      key = parts[1] "/" parts[count]
    } else next
    # macOS ps 的 RSS 和 VSZ 均以 KiB 输出。
    rows = rows sprintf("@ %s  %.1f  %s  %.1f\n", key, $4/1024, $5, $6/1024)
  }
  END {
    if (!pid) exit
    print pid, cpu
    if (zombies[pid]) print "% zombie ", zombies[pid]
    printf "%s", rows
  }') || exit 1
[[ -n "$snapshot" ]] || exit 0
read -r PID CPU <<< "$snapshot"

THRD=$(ps -M -p "$PID" 2>/dev/null | awk 'END { print NR ? NR - 1 : 0 }')
# 主进程的 physical footprint 与其他进程的 RSS 分开记录。
FP_MIB=$(top -l 1 -pid "$PID" -stats pid,mem 2>/dev/null | awk -v pid="$PID" '
  $1 == pid && $NF ~ /^[0-9.]+[KMG]$/ {
    value = $NF + 0
    if ($NF ~ /K$/) value /= 1024
    if ($NF ~ /G$/) value *= 1024
    printf "%.0f", value
    exit
  }')
DATA_MIB=$(du -sm "$DATA_DIR" 2>/dev/null | awk '{print $1}')

log_target "$LOG" || exit 1
{
  if [[ ! -s "$LOG" ]]; then
    printf '# Voidnix Prod Monitor %s\n' "$TODAY"
    printf '# time  fp_mib  cpu%%  threads  data_mib\n# @ source/bin  rss_mib  cpu%%  vsz_mib\n# %% zombie  N\n'
  fi
  printf '%s  %s  %s  %s  %s\n' "$(date '+%H:%M:%S')" "${FP_MIB:--}" "$CPU" "$THRD" "${DATA_MIB:--}"
  if [[ "$snapshot" == *$'\n'* ]]; then printf '%s\n' "${snapshot#*$'\n'}"; fi
} >> "$LOG" || exit 1

# CPU 超限时最多每个冷却期抓一次栈，分析脚本跳过关联注释。
STACK_DIR="$LOG_DIR/stacks"
STACK_STATE="$LOG_DIR/.cpu-stack-last"
if awk -v c="$CPU" -v t="$CPU_THRESHOLD" 'BEGIN{exit !(c+0 >= t)}'; then
  NOW=$(date +%s)
  log_target "$STACK_STATE" || exit 1
  LAST=$(cat "$STACK_STATE" 2>/dev/null)
  case "$LAST" in ''|*[!0-9]*) LAST=0 ;; esac
  if [ $((NOW - LAST)) -ge "$STACK_COOLDOWN" ]; then
    log_directory "$STACK_DIR" || exit 1
    STAMP=$(date '+%Y%m%d-%H%M%S')
    FILE="$STACK_DIR/cpu-$STAMP.txt"
    [[ ! -e "$FILE" && ! -L "$FILE" ]] || exit 1
    if sample "$PID" "$STACK_SECONDS" -mayDie -file "$FILE" >/dev/null 2>&1; then
      printf '%s' "$NOW" > "$STACK_STATE"
      printf '# [stack] %s cpu=%s -> stacks/cpu-%s.txt\n' "$(date '+%H:%M:%S')" "$CPU" "$STAMP" >> "$LOG"
    fi
    find "$STACK_DIR" -type f -name "cpu-*.txt" -mtime "+$KEEP_DAYS" -delete 2>/dev/null
  fi
fi
