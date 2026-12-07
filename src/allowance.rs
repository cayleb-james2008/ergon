//! Stops a runaway agent before it burns a person's AI plan. Plans like OpenCode Go give each
//! seat a 5-hour window (20% of the month) and a weekly window (50%); running one dry locks
//! the person out of their own desk. We watch what their agents have used in the same windows
//! (from the usage ledger, at the prices on the pricing page, so it is an estimate), and park
//! a run at 80% with the usual approve-to-continue card. Pay-per-token keys get a plain
//! daily dollar cap. Both are off until an admin sets a number in the routing policy.

use crate::model_router::RoutingPolicy;
use crate::records::UsageLedgerEntry;

const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 24 * HOUR_MS;
/// Stop here so the person still has the last fifth of the window to approve and carry on.
const STOP_AT: f64 = 0.8;

/// One window, and how much of it is used.
pub struct Window {
    pub label: &'static str,
    pub limit_usd: f64,
    pub spent_usd: f64,
}

/// The window closest to its stop point, so a run can be parked the moment it gets there.
pub fn tightest(
    policy: &RoutingPolicy,
    ledger: &[UsageLedgerEntry],
    now_ms: u64,
) -> Option<Window> {
    let month = policy.allowance_monthly_usd;
    let windows = [
        ("5-hour AI allowance", 5 * HOUR_MS, month * 0.2 * STOP_AT),
        ("weekly AI allowance", 7 * DAY_MS, month * 0.5 * STOP_AT),
        ("daily AI spending cap", DAY_MS, policy.daily_cap_usd),
    ];
    windows
        .into_iter()
        .filter(|(_, _, limit)| *limit > 0.0)
        .map(|(label, span, limit_usd)| {
            let from = now_ms.saturating_sub(span);
            let spent_usd = ledger
                .iter()
                .filter(|e| e.ts_ms >= from)
                .map(|e| e.usage.cost_usd)
                .sum();
            Window {
                label,
                limit_usd,
                spent_usd,
            }
        })
        .max_by(|a, b| (a.spent_usd / a.limit_usd).total_cmp(&(b.spent_usd / b.limit_usd)))
}

impl Window {
    pub fn reached(&self) -> bool {
        self.spent_usd >= self.limit_usd
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::RunUsage;

    fn spent(ts_ms: u64, cost_usd: f64) -> UsageLedgerEntry {
        UsageLedgerEntry {
            ts_ms,
            run_id: String::new(),
            thread_id: String::new(),
            person_id: "p".into(),
            engagement_id: None,
            client_id: None,
            source: "agent".into(),
            finished: true,
            answered: true,
            usage: RunUsage {
                cost_usd,
                ..RunUsage::default()
            },
        }
    }

    fn policy(month: f64, daily: f64) -> RoutingPolicy {
        RoutingPolicy {
            allowance_monthly_usd: month,
            daily_cap_usd: daily,
            ..RoutingPolicy::default()
        }
    }

    #[test]
    fn off_until_an_admin_sets_a_number() {
        assert!(tightest(&policy(0.0, 0.0), &[spent(1_000, 9_999.0)], 2_000).is_none());
    }

    #[test]
    fn stops_at_four_fifths_of_the_five_hour_window() {
        // $60 a month: 20% is $12 an hour-window, 80% of that is $9.60.
        let now = 10 * HOUR_MS;
        let p = policy(60.0, 0.0);
        assert!(!tightest(&p, &[spent(now - HOUR_MS, 9.0)], now)
            .unwrap()
            .reached());
        let r = tightest(
            &p,
            &[spent(now - HOUR_MS, 9.0), spent(now - 2 * HOUR_MS, 0.7)],
            now,
        )
        .unwrap();
        assert!(r.reached());
        assert_eq!(r.label, "5-hour AI allowance");
        assert!((r.limit_usd - 9.6).abs() < 1e-9);
    }

    #[test]
    fn old_spending_falls_out_of_the_window() {
        let now = 10 * HOUR_MS;
        // Spent long ago: gone from the 5-hour window, still counted in the weekly one.
        let r = tightest(&policy(60.0, 0.0), &[spent(now - 6 * HOUR_MS, 20.0)], now).unwrap();
        assert_eq!(r.label, "weekly AI allowance");
        assert!(
            !tightest(&policy(60.0, 0.0), &[spent(DAY_MS, 500.0)], 9 * DAY_MS)
                .unwrap()
                .reached()
        );
    }

    #[test]
    fn pay_per_token_keys_get_a_daily_dollar_cap() {
        let now = 3 * DAY_MS;
        let r = tightest(&policy(0.0, 5.0), &[spent(now - HOUR_MS, 5.5)], now).unwrap();
        assert_eq!(r.label, "daily AI spending cap");
        assert!(
            !tightest(&policy(0.0, 5.0), &[spent(now - 2 * DAY_MS, 50.0)], now)
                .unwrap()
                .reached()
        );
    }
}
