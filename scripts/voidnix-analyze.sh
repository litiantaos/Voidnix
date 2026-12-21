#!/bin/bash
# 用法：bash scripts/voidnix-analyze.sh [天数，默认 7]
set -euo pipefail

days=${1:-7}
[[ $days =~ ^[1-9][0-9]*$ ]] || { echo "天数必须为正整数" >&2; exit 1; }
echo "=== Voidnix 资源分析（最近 $days 天）==="

for ((i = 0; i < days; i++)); do
  day=$(date -v-"$i"d '+%Y-%m-%d')
  log="$HOME/Library/Logs/Voidnix/monitor-$day.log"
  [[ -f "$log" ]] || continue

  awk -v day="$day" -v today="$((i == 0))" '
    $1 ~ /^[0-9][0-9]:/ {
      valid = NF == 5 && $2 ~ /^[0-9]+$/
      if (!valid) next
      fp = $2 + 0
      if (!n) first = low = high = fp
      if (fp < low) low = fp
      if (fp > high) high = fp
      if ($3 > cpu) cpu = $3
      sum += fp
      threads = $4
      data = $5
      n++
      if (today) recent[n % 20] = sprintf("  %s  FP=%6sMB  CPU=%5s%%  THR=%s  DATA=%sMB", $1, fp, $3, threads, data)
      next
    }
    valid && $1 == "%" && $2 == "zombie" {
      zombies++
      if ($3 > peak) peak = $3
      if (today) recent[n % 20] = recent[n % 20] "  ZOMBIE=" $3
    }
    valid && $1 == "@" && NF == 5 {
      key = $2
      rss = $3 + 0
      if (!count[key]++ || rss < minrss[key]) minrss[key] = rss
      if (rss > maxrss[key]) maxrss[key] = rss
      if ($4 > childcpu[key]) childcpu[key] = $4
    }
    END {
      if (!n) exit
      print day
      printf "  samples=%-4d  FP[%.0f ~ %.0f ~ %.0f]  drift=%+.0f  cpu_max=%.1f%%  threads=%d  data=%sMB\n",
             n, low, sum/n, high, fp-first, cpu, threads, data
      if (zombies) printf "  zombie: samples=%-4d  max=%d\n", zombies, peak
      for (key in count)
        printf "    %-32s n=%-4d rss[%.1f ~ %.1f]  cpu_max=%.1f%%\n",
               key, count[key], minrss[key], maxrss[key], childcpu[key] | "sort"
      close("sort")
      if (fp-first > 20) print "  [!] 主进程 FP 单日漂移 >20MB"
      if (peak >= 5) print "  [!] 僵尸子进程峰值 " peak "，请检查回收逻辑"
      if (today) {
        print "=== 今日最近 20 个采样点 ==="
        for (j = n > 20 ? n-19 : 1; j <= n; j++) print recent[j % 20]
      }
      print ""
    }
  ' "$log"
done
