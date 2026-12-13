use super::{
    Metric, SliceKey, SliceMetrics,
    metrics::{MIN_CONTRIBUTORS, metric, service_ratio},
    slices::reduce_selected,
    summarize,
};
use crate::{modules::verification::VerifiedFact, platform::policy::parent_area};
use chrono::{Datelike, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
pub struct Filters<'a> {
    carrier: &'a str,
    band: Option<i16>,
    context: Option<&'a str>,
}

impl<'a> Filters<'a> {
    pub fn new(carrier: &'a str, band: Option<i16>, context: Option<&'a str>) -> Option<Self> {
        (matches!(carrier, "Globe" | "Smart" | "DITO")
            && matches!(band, None | Some(0..=3))
            && matches!(context, None | Some("indoor" | "outdoor" | "unknown")))
        .then_some(Self {
            carrier,
            band,
            context,
        })
    }

    fn matches(self, key: &SliceKey) -> bool {
        key.carrier == self.carrier
            && self.band.is_none_or(|b| b == key.band)
            && self.context.is_none_or(|c| c == key.context)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub week: NaiveDate,
    pub count_unit: Cow<'static, str>,
    pub median_method: Cow<'static, str>,
    pub service_method: Cow<'static, str>,
    pub metrics: SliceMetrics,
}

/// One configured area and week. No query can change the cell roster or access raw inputs.
pub struct AreaCoverage {
    pub(super) week: NaiveDate,
    pub(super) cells: BTreeSet<String>,
    pub(super) slices: BTreeMap<SliceKey, SliceMetrics>,
    pub(super) sampled: BTreeSet<(String, String)>,
}

impl AreaCoverage {
    /// Supply the pilot roster independently of the week's observations.
    pub fn build(
        area: &str,
        week: NaiveDate,
        configured_cells: &[&str],
        facts: &[VerifiedFact],
    ) -> Option<Self> {
        if week.weekday() != Weekday::Mon || configured_cells.is_empty() {
            return None;
        }
        let mut cells = BTreeSet::new();
        for &cell in configured_cells {
            let index = cell.parse().ok()?;
            if parent_area(index)?.to_string() != area || index.to_string() != cell {
                return None;
            }
            cells.insert(cell.to_owned());
        }
        let selected: Vec<_> = facts
            .iter()
            .filter(|f| f.area == area && f.week == week && cells.contains(&f.cell))
            .collect();
        let sampled = sampled_pairs(&selected);
        let slices = reduce_selected(selected)
            .into_iter()
            .filter_map(|row| {
                let metrics = summarize(Some(&row));
                (metrics != summarize(None)).then_some((row.key, metrics))
            })
            .collect();
        Some(Self {
            week,
            cells,
            slices,
            sampled,
        })
    }

    pub fn gap_class(&self, cell: &str, carrier: &str) -> GapClass {
        if self
            .sampled
            .contains(&(cell.to_owned(), carrier.to_owned()))
        {
            GapClass::Sampled
        } else {
            GapClass::UnderSampled
        }
    }

    pub fn released_cells(&self, filters: Filters<'_>) -> BTreeMap<String, Summary> {
        let mut rows: BTreeMap<_, Vec<_>> = self
            .cells
            .iter()
            .map(|cell| (cell.clone(), Vec::new()))
            .collect();
        for (key, values) in &self.slices {
            if filters.matches(key) {
                rows.get_mut(&key.cell)
                    .expect("configured cell")
                    .push(values);
            }
        }
        rows.into_iter()
            .map(|(cell, values)| (cell, rollup(self.week, &values)))
            .collect()
    }

    pub fn area_summary(&self, filters: Filters<'_>) -> Summary {
        let rows: Vec<_> = self
            .slices
            .iter()
            .filter(|(key, _)| filters.matches(key))
            .map(|(_, v)| v)
            .collect();
        rollup(self.week, &rows)
    }

    pub fn week(&self) -> NaiveDate {
        self.week
    }

    pub fn cells(&self) -> &BTreeSet<String> {
        &self.cells
    }

    pub fn visible_slices(&self) -> impl Iterator<Item = (&SliceKey, &SliceMetrics)> {
        self.slices.iter()
    }
}

fn median<T: Copy>(
    rows: &[&SliceMetrics],
    select: impl Fn(&SliceMetrics) -> Metric<T>,
    compare: fn(&T, &T) -> std::cmp::Ordering,
    midpoint: fn(T, T) -> T,
) -> Metric<T> {
    let mut count = 0;
    let mut values: Vec<_> = rows
        .iter()
        .filter_map(|row| {
            let m = select(row);
            let value = m.value?;
            count += m.count?;
            Some(value)
        })
        .collect();
    metric(count, || {
        values.sort_unstable_by(compare);
        midpoint(values[(values.len() - 1) / 2], values[values.len() / 2])
    })
}

fn rollup(week: NaiveDate, rows: &[&SliceMetrics]) -> Summary {
    let (failures, count) = rows
        .iter()
        .filter_map(|row| row.service.failures.zip(row.service.failure_percent.count))
        .fold((0, 0), |(f, n), (x, y)| (f + x, n + y));
    // Published speeds are already in tenths. Average in tenths before rounding ties up.
    let speed =
        |a: f64, b: f64| ((a * 10.0).round() + (b * 10.0).round() + 1.0).div_euclid(2.0) / 10.0;
    Summary {
        week,
        count_unit: Cow::Borrowed("observations_across_slices"),
        median_method: Cow::Borrowed("median_of_visible_slice_medians"),
        service_method: Cow::Borrowed("summed_failures_over_summed_observations"),
        metrics: SliceMetrics {
            service: service_ratio(failures, count),
            download_mbps: median(rows, |m| m.download_mbps, f64::total_cmp, speed),
            upload_mbps: median(rows, |m| m.upload_mbps, f64::total_cmp, speed),
            latency_ms: median(rows, |m| m.latency_ms, i64::cmp, |a, b| (a + b + 1) / 2),
            lte_rsrp_dbm: median(
                rows,
                |m| m.lte_rsrp_dbm,
                f64::total_cmp,
                |a, b| (a + b) / 2.0,
            ),
            nr_ss_rsrp_dbm: median(
                rows,
                |m| m.nr_ss_rsrp_dbm,
                f64::total_cmp,
                |a, b| (a + b) / 2.0,
            ),
        },
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum GapClass {
    UnderSampled,
    Sampled,
}

// Retain only the classification once the weekly distinct-account check is done.
fn sampled_pairs(facts: &[&VerifiedFact]) -> BTreeSet<(String, String)> {
    let mut accounts = BTreeMap::new();
    for fact in facts {
        accounts
            .entry((&fact.cell, &fact.carrier))
            .or_insert_with(BTreeSet::new)
            .insert(fact.account_id);
    }
    accounts
        .into_iter()
        .filter(|(_, people)| people.len() >= MIN_CONTRIBUTORS)
        .map(|((cell, carrier), _)| (cell.clone(), carrier.clone()))
        .collect()
}
