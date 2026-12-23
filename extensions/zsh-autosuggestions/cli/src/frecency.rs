//! Frecency 评分。
//!
//! 核心公式（归一化到 0..1）：
//! ```text
//! raw     = (count + 1)^0.7 * exp(-dt / decay_secs)
//! base    = raw / (raw + K)          // K=10，饱和曲线
//! penalty = 1 - sqrt(fail_rate) * fail_penalty   // 失败率折扣
//! boost   = 0.7 + 0.3 * accept_rate  // 接受率加成
//! score   = base * penalty * boost
//! ```

use std::time::SystemTime;

const K: f64 = 10.0;
const POWER: f64 = 0.7;

#[derive(Debug)]
pub struct CommandStat {
    pub command: String,
    pub count: u64,
    pub last_used: i64,
    pub fail_count: u64,
    pub accept_count: u64,
    pub reject_count: u64,
}

/// 衰减时间常数以秒计，经过一个时间常数后权重为 1/e。失败惩罚：`score *= 1 - sqrt(fail_rate) * fail_penalty`。
/// 接受加成：`score *= 0.7 + 0.3 * accept_rate`（accept_rate=1.0 不衰减，=0 时 ×0.7）。
pub fn compute(
    stats: impl IntoIterator<Item = CommandStat>,
    now: SystemTime,
    decay_secs: f64,
    fail_penalty: f64,
) -> Vec<(String, f64)> {
    let now_secs = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;

    let mut scored: Vec<(String, f64)> = stats
        .into_iter()
        .map(|s| {
            let dt = (now_secs - s.last_used).max(0) as f64;
            let recency = (-dt / decay_secs).exp();
            let raw = ((s.count as f64) + 1.0).powf(POWER) * recency;
            let mut score = raw / (raw + K);

            if s.count > 0 && s.fail_count > 0 {
                // fail_count 来自 signals（不去重），count 来自 history（受
                // HIST_IGNORE_DUPS 去重），二者不同总体，fail_count 可能 > count。
                // clamp 到 1.0 防止 sqrt(>1)*fail_penalty > 1 导致 score 钳 0。
                let fail_rate = (s.fail_count as f64 / s.count as f64).min(1.0);
                score *= 1.0 - fail_rate.sqrt() * fail_penalty;
            }

            let signals = s.accept_count + s.reject_count;
            if signals > 0 {
                let accept_rate = s.accept_count as f64 / signals as f64;
                score *= 0.7 + 0.3 * accept_rate;
            }

            (s.command, score.max(0.0))
        })
        .collect();

    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tests::default_inputs, SECONDS_PER_DAY};
    use std::time::Duration;

    const NOW: i64 = 1_700_000_000;

    fn score(stats: impl IntoIterator<Item = CommandStat>) -> Vec<(String, f64)> {
        let inputs = default_inputs();
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(NOW as u64);
        compute(stats, now, inputs.decay_secs, inputs.fail_penalty)
    }

    #[test]
    fn default_time_weight_decays_to_one_over_e_after_seven_days() {
        let scored = score([
            stat("now", 1, NOW),
            stat("week", 1, NOW - 7 * SECONDS_PER_DAY),
        ]);
        // 由饱和后的分数还原原始权重，避免误把最终分数的比例当作时间因子。
        let raw = |value: f64| K * value / (1.0 - value);
        let today = raw(scored[0].1);
        assert!((today - 2.0_f64.powf(POWER)).abs() < 1e-12);
        assert!((raw(scored[1].1) / today - 1.0 / std::f64::consts::E).abs() < 1e-12);
    }

    fn stat(cmd: &str, count: u64, last_used: i64) -> CommandStat {
        CommandStat {
            command: cmd.to_string(),
            count,
            last_used,
            fail_count: 0,
            accept_count: 0,
            reject_count: 0,
        }
    }

    #[test]
    fn high_count_beats_low() {
        let stats = vec![
            stat("hot", 200, NOW - 2 * SECONDS_PER_DAY),
            stat("cold", 3, NOW),
        ];
        let scored = score(stats);
        assert_eq!(scored[0].0, "hot");
        assert!(scored[0].1 > scored[1].1);
    }

    #[test]
    fn recent_beats_old() {
        let stats = vec![
            stat("recent", 10, NOW),
            stat("old", 10, NOW - 30 * SECONDS_PER_DAY),
        ];
        let scored = score(stats);
        assert_eq!(scored[0].0, "recent");
    }

    #[test]
    fn fail_rate_lowers_score() {
        let good = stat("good", 10, NOW);
        let mut bad = stat("bad", 10, NOW);
        bad.fail_count = 8;
        let scored = score([good, bad]);
        assert_eq!(scored[0].0, "good");
        assert!(scored[0].1 > scored[1].1);
    }

    #[test]
    fn accept_rate_boosts_score() {
        let mut low_accept = stat("low", 10, NOW);
        low_accept.accept_count = 1;
        low_accept.reject_count = 9;
        let mut high_accept = stat("high", 10, NOW);
        high_accept.accept_count = 9;
        high_accept.reject_count = 1;
        let scored = score([low_accept, high_accept]);
        assert_eq!(scored[0].0, "high");
    }

    #[test]
    fn fail_count_exceeds_count_does_not_zero() {
        // fail_count 来自 signals（不去重），count 来自 history（HIST_IGNORE_DUPS 去重），
        // 实际可能出现 fail_count > count。clamp 到 1.0 后 score 应 > 0，
        // 且不超过「同 count 但 fail_count == count」（全失败率）的下界。
        let mut over = stat("over", 1, NOW);
        over.fail_count = 5; // fail_count > count
        let mut full = stat("full", 1, NOW);
        full.fail_count = 1; // fail_count == count（全失败率）
        let scored = score([over, full]);
        let score_over = scored.iter().find(|(c, _)| c == "over").unwrap().1;
        let score_full = scored.iter().find(|(c, _)| c == "full").unwrap().1;
        assert!(score_over > 0.0, "fail_count>count 不应被钳为 0");
        assert!(
            (score_over - score_full).abs() < 1e-9,
            "fail_count>count 经 clamp 后应等同全失败率"
        );
    }
}
