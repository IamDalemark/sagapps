use super::facts;
use crate::modules::measurements::{
    Evidence,
    cohort::{self, Candidate},
    evidence,
};
use chrono::{DateTime, Utc};
use sqlx::{Postgres, Transaction};
use std::collections::HashMap;
use uuid::Uuid;

pub(super) async fn lock(
    tx: &mut Transaction<'_, Postgres>,
    reading: &Evidence,
) -> Result<(), sqlx::Error> {
    let cohort = format!(
        "{}/{}/{}/{}",
        reading.cell, reading.carrier, reading.context, reading.band
    );
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,302))")
        .bind(cohort)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(super) async fn record(
    tx: &mut Transaction<'_, Postgres>,
    reading: &Evidence,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let candidates = cohort::peers(&mut **tx, reading).await?;
    if candidates.is_empty() {
        return Ok(());
    }
    let ids: Vec<_> = candidates.iter().map(|candidate| candidate.id).collect();
    let eligible: HashMap<Uuid, bool> = sqlx::query_as(
        "SELECT reading_id,state='pending' FROM decisions WHERE reading_id=ANY($1)
         AND (state='verified' OR (state='pending' AND deadline>$2))
         ORDER BY reading_id FOR UPDATE",
    )
    .bind(ids)
    .bind(now)
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .collect();
    let mut mask = 0;
    let mut pending_peers = Vec::new();
    for peer in candidates {
        let Some(&pending) = eligible.get(&peer.id) else {
            continue;
        };
        let Some(fields) = fields(reading, &peer) else {
            continue;
        };
        let first = reading.id.min(peer.id);
        let second = reading.id.max(peer.id);
        sqlx::query(
            "INSERT INTO peer_matches(first_reading_id,second_reading_id,fields,matched_at)
             VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING",
        )
        .bind(first)
        .bind(second)
        .bind(fields)
        .bind(now)
        .execute(&mut **tx)
        .await?;
        let peer_mask = facts::mask(&reading.outcome, fields);
        mask |= peer_mask;
        if pending {
            pending_peers.push((peer.id, peer_mask));
        }
    }
    if mask != 0 {
        facts::freeze(tx, reading, mask, now).await?;
    }
    for (id, mask) in pending_peers {
        if let Some(peer) = evidence(&mut **tx, id).await? {
            facts::freeze(tx, &peer, mask, now).await?;
        }
    }
    Ok(())
}

fn fields(reading: &Evidence, peer: &Candidate) -> Option<&'static [&'static str]> {
    let same_signal = reading.payload["signal_type"]
        .as_str()
        .is_some_and(|metric| peer.signal_type.as_deref() == Some(metric))
        && reading.payload["signal_dbm"]
            .as_i64()
            .zip(
                peer.signal_dbm
                    .as_deref()
                    .and_then(|signal| signal.parse::<i64>().ok()),
            )
            .is_some_and(|(left, right)| left.abs_diff(right) <= 15);
    match (reading.outcome.as_str(), same_signal) {
        ("no_service", _) => Some(&["no_service"]),
        ("measured", true) => Some(&["download_kbps", "upload_kbps", "latency_ms", "signal_dbm"]),
        ("measured", false) => Some(&["download_kbps", "upload_kbps", "latency_ms"]),
        ("signal_only", true) => Some(&["signal_dbm"]),
        _ => None,
    }
}
