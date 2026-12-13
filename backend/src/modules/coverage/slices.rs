use crate::modules::verification::VerifiedFact;
use chrono::NaiveDate;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SliceKey {
    pub week: NaiveDate,
    pub cell: String,
    pub carrier: String,
    pub band: i16,
    pub context: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SliceInputs {
    pub key: SliceKey,
    pub service_available: Vec<bool>,
    pub download_kbps: Vec<i64>,
    pub upload_kbps: Vec<i64>,
    pub latency_ms: Vec<i32>,
    pub signal_dbm: BTreeMap<String, Vec<i16>>,
}

#[derive(Default)]
struct Contributor {
    service_available: Option<bool>,
    download_kbps: Option<i64>,
    upload_kbps: Option<i64>,
    latency_ms: Option<i32>,
    signal_dbm: BTreeMap<String, i16>,
}

pub fn reduce_verified(facts: &[VerifiedFact]) -> Vec<SliceInputs> {
    reduce_selected(facts.iter().collect())
}

pub(super) fn reduce_selected(mut ordered: Vec<&VerifiedFact>) -> Vec<SliceInputs> {
    ordered.sort_unstable_by_key(|fact| (fact.captured_at, fact.reading_id));
    let mut slices = BTreeMap::<SliceKey, BTreeMap<Uuid, Contributor>>::new();
    for fact in ordered {
        let key = SliceKey {
            week: fact.week,
            cell: fact.cell.clone(),
            carrier: fact.carrier.clone(),
            band: fact.band,
            context: fact.context.clone(),
        };
        let contribution = slices
            .entry(key)
            .or_default()
            .entry(fact.account_id)
            .or_default();
        contribution.service_available = contribution.service_available.or(fact.service_available);
        contribution.download_kbps = contribution.download_kbps.or(fact.download_kbps);
        contribution.upload_kbps = contribution.upload_kbps.or(fact.upload_kbps);
        contribution.latency_ms = contribution.latency_ms.or(fact.latency_ms);
        if let (Some(kind @ ("lte_rsrp" | "nr_ss_rsrp")), Some(dbm)) =
            (fact.signal_type.as_deref(), fact.signal_dbm)
        {
            contribution.signal_dbm.entry(kind.into()).or_insert(dbm);
        }
    }
    slices
        .into_iter()
        .map(|(key, people)| {
            let mut row = SliceInputs {
                key,
                service_available: Vec::new(),
                download_kbps: Vec::new(),
                upload_kbps: Vec::new(),
                latency_ms: Vec::new(),
                signal_dbm: BTreeMap::new(),
            };
            for contribution in people.into_values() {
                row.service_available.extend(contribution.service_available);
                row.download_kbps.extend(contribution.download_kbps);
                row.upload_kbps.extend(contribution.upload_kbps);
                row.latency_ms.extend(contribution.latency_ms);
                for (kind, dbm) in contribution.signal_dbm {
                    row.signal_dbm.entry(kind).or_default().push(dbm);
                }
            }
            row
        })
        .collect()
}
