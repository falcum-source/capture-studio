//! Session-only measurements. The listener already owns the clock, viewer
//! counts and deduplicated paid events. No second connection or UI timer.
use super::Board;
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_secs(30);
const LIMIT: usize = 2880; // The chart is bounded, even for an all-day stream.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Payment {
    currency: [u8; 3],
    micros: u64,
}

impl Payment {
    pub(super) fn youtube(code: &str, micros: u64) -> Option<Self> {
        let currency: [u8; 3] = code.as_bytes().try_into().ok()?;
        if !currency.iter().all(u8::is_ascii_alphabetic) {
            return None;
        }
        let micros = micros.checked_mul(7)? / 10;
        Some(Self {
            currency: currency.map(|b| b.to_ascii_uppercase()),
            micros,
        })
    }

    pub(super) fn bits(count: u64) -> Option<Self> {
        Some(Self {
            currency: *b"USD",
            micros: count.checked_mul(10_000)?,
        })
    }

    pub(super) fn subs(tier: &str, count: u64) -> Option<Self> {
        let price: u64 = match tier {
            "3000" | "3" | "tier3" => 2499,
            "2000" | "2" | "tier2" => 999,
            _ => 499,
        };
        Some(Self {
            currency: *b"USD",
            micros: count.checked_mul(price * 5_000)?,
        })
    }
}

#[derive(Default)]
pub(super) struct History {
    samples: VecDeque<(Instant, [Option<u64>; 3])>,
    // Retain full-session averages and peaks after older points leave the plot.
    prior: [Totals; 3],
    // Twitch uses USD. Keep YouTube's reported currencies separate.
    income: [BTreeMap<[u8; 3], u64>; 2],
    pub(super) views: [Option<u64>; 2],
}

impl History {
    pub(super) fn credit(&mut self, source: usize, paid: Payment) {
        let ledger = &mut self.income[usize::from(source != 0)];
        if ledger.len() >= 32 && !ledger.contains_key(&paid.currency) {
            return;
        }
        let total = ledger.entry(paid.currency).or_default();
        *total = total.saturating_add(paid.micros);
    }

    fn revenue(&self, filter: usize) -> Vec<String> {
        let mut totals = BTreeMap::<_, u64>::new();
        for (i, ledger) in self.income.iter().enumerate() {
            if filter == 0 || filter == i + 1 {
                for (currency, amount) in ledger {
                    let total = totals.entry(*currency).or_default();
                    *total = total.saturating_add(*amount);
                }
            }
        }
        totals
            .into_iter()
            .map(|(currency, micros)| {
                let code = std::str::from_utf8(&currency).unwrap();
                let symbol = match code {
                    "USD" => "$",
                    "EUR" => "€",
                    "GBP" => "£",
                    _ => code,
                };
                let space = if symbol == code { " " } else { "" };
                let cents = micros.saturating_add(5_000) / 10_000;
                format!("{symbol}{space}{}.{:02}", cents / 100, cents % 100)
            })
            .collect()
    }
}

#[derive(Default, Clone, Copy)]
struct Totals {
    sum: u128,
    count: u64,
    peak: Option<u64>,
}
impl Totals {
    fn add(&mut self, n: u64) {
        self.sum += u128::from(n);
        self.count += 1;
        self.peak = Some(self.peak.unwrap_or(0).max(n));
    }
}

#[derive(Default)]
pub struct Stats {
    totals: Totals,
    pub current: Option<u64>,
    pub points: Vec<(Instant, u64)>,
    pub revenue: Vec<String>,
    pub youtube_views: Option<u64>,
}

impl Stats {
    pub fn average(&self) -> Option<f64> {
        if self.totals.count == 0 {
            return None;
        }
        Some(self.totals.sum as f64 / self.totals.count as f64)
    }
    pub fn peak(&self) -> Option<u64> {
        self.totals.peak
    }
}

impl Board {
    fn counts(&self) -> [Option<u64>; 3] {
        let [t, a, b, _] = self.channels.map(|c| c.count);
        let add = |a, b| [a, b].into_iter().flatten().reduce(u64::saturating_add);
        let youtube = add(a, b);
        [add(t, youtube), t, youtube]
    }

    // Sample steady counts every 30 seconds. Coalesce nearly simultaneous
    // provider updates, but retain changes between regular snapshots.
    pub fn sample_viewers(&mut self, now: Instant) {
        let counts = self.counts();
        if counts[0].is_none() {
            return;
        }
        let samples = &mut self.history.samples;
        if let Some((at, last)) = samples.back() {
            let age = now.saturating_duration_since(*at);
            if now < *at || (*last == counts && age < INTERVAL) {
                return;
            }
            if age < Duration::from_secs(2)
                && !last
                    .iter()
                    .zip(counts)
                    .any(|(old, new)| old.is_some() && new.is_none())
            {
                samples.pop_back();
            }
        }
        if samples.len() == LIMIT {
            let (_, oldest) = samples.pop_front().unwrap();
            for (group, value) in self.history.prior.iter_mut().zip(oldest) {
                if let Some(n) = value {
                    group.add(n);
                }
            }
        }
        samples.push_back((now, counts));
        self.revision = self.revision.wrapping_add(1);
    }

    /// The dock shares the chat filters (0 all, 1 Twitch, 2 YouTube).
    pub fn stats(&self, filter: usize) -> Stats {
        let filter = filter.min(2);
        let mut totals = self.history.prior[filter];
        let points = self
            .history
            .samples
            .iter()
            .filter_map(|(at, counts)| {
                let value = counts[filter]?;
                totals.add(value);
                Some((*at, value))
            })
            .collect();
        Stats {
            totals,
            current: self.counts()[filter],
            points,
            revenue: self.history.revenue(filter),
            youtube_views: if filter == 1 {
                None
            } else {
                self.history
                    .views
                    .into_iter()
                    .flatten()
                    .reduce(u64::saturating_add)
            },
        }
    }
}
