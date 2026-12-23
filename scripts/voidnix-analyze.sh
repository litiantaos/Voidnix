#!/bin/bash
# 用法：bash scripts/voidnix-analyze.sh [天数，默认 7]
set -euo pipefail
export LC_ALL=C

days=${1:-7}
[[ $days =~ ^[1-9][0-9]*$ ]] || { echo "天数必须为正整数" >&2; exit 1; }
echo "=== Voidnix 资源分析（最近 $days 天）==="

for ((i = 0; i < days; i++)); do
  day=$(date -v-"$i"d '+%Y-%m-%d')
  log="$HOME/Library/Logs/Voidnix/monitor-$day.log"
  [[ -f "$log" && -O "$log" && ! -L "$log" ]] || continue

  awk -v day="$day" -v today="$((i == 0))" '
    BEGIN { limit = 20; drift_limit = 20; zombie_limit = 5 }
    function size(value) { return value == "-" ? value : value "MiB" }
    $1 ~ /^[0-9][0-9]:/ {
      valid = NF == 5 && ($2 == "-" || $2 ~ /^[0-9]+$/)
      if (!valid) next
      # top 缺值时保留同一轮的进程统计，不把未知足迹当作零。
      if ($2 != "-") {
        fp = $2 + 0
        if (!measured) first = low = high = fp
        measured++
        if (fp < low) low = fp
        if (fp > high) high = fp
        sum += fp
      }
      if ($3 > cpu) cpu = $3
      threads = $4
      data = $5
      n++
      if (today) recent[n % limit] = sprintf("  %s  FP=%9s  CPU=%5s%%  THR=%s  DATA=%s", $1, size($2), $3, threads, size(data))
      next
    }
    valid && $1 == "%" && $2 == "zombie" {
      zombies++
      if ($3 > peak) peak = $3
      if (today) recent[n % limit] = recent[n % limit] "  ZOMBIE=" $3
    }
    valid && $1 == "@" && NF >= 5 {
      # 名称允许空格，最后三列依次是 RSS、CPU 和 VSZ。
      key = $2
      for (i = 3; i <= NF - 3; i++) key = key " " $i
      rss = $(NF-2) + 0
      usage = $(NF-1) + 0
      if (!count[key]++ || rss < minrss[key]) minrss[key] = rss
      if (rss > maxrss[key]) maxrss[key] = rss
      if (usage > childcpu[key]) childcpu[key] = usage
    }
    END {
      if (!n) exit
      print day
      printf "  samples=%-4d  ", n
      if (measured) printf "FP[%.0f ~ %.0f ~ %.0f]MiB  drift=%+.0fMiB", low, sum/measured, high, fp-first
      else printf "FP=-"
      printf "  cpu_max=%.1f%%  threads=%d  data=%s\n", cpu, threads, size(data)
      if (zombies) printf "  zombie: samples=%-4d  max=%d\n", zombies, peak
      for (key in count)
        printf "    %-32s n=%-4d rss[%.1f ~ %.1f]MiB  cpu_max=%.1f%%\n",
               key, count[key], minrss[key], maxrss[key], childcpu[key] | "sort"
      close("sort")
      if (fp-first > drift_limit) print "  [!] 主进程 FP 单日漂移 >" drift_limit "MiB"
      if (peak >= zombie_limit) print "  [!] 僵尸子进程峰值 " peak "，请检查回收逻辑"
      if (today) {
        print "=== 今日最近 " limit " 个采样点 ==="
        for (j = n > limit ? n-limit+1 : 1; j <= n; j++) print recent[j % limit]
      }
      print ""
    }
  ' "$log"
done
