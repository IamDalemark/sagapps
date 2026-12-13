use super::{AreaCoverage, SliceKey, SliceMetrics, verified_for_area_week};
use crate::platform::{
    outbox,
    policy::{keccak256, parent_area},
};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc, Weekday};
use serde::{Deserialize, Serialize};
use sqlx::{Error, Postgres, Transaction, types::Json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

type Tx<'a> = Transaction<'a, Postgres>;
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, PartialEq, Eq)]
pub enum State {
    Early,
    Delayed,
    Published,
    Quarantined,
}

#[derive(sqlx::FromRow, Serialize, Debug, PartialEq)]
pub struct Manifest {
    pub week: NaiveDate,
    pub id: Uuid,
    pub version: i32,
    pub method: String,
    pub cutoff: DateTime<Utc>,
    pub generated_at: DateTime<Utc>,
    pub digest: String,
    pub delayed: bool,
}

#[derive(Serialize, Deserialize)]
struct Row {
    cell: String,
    carrier: String,
    band: i16,
    context: String,
    metrics: SliceMetrics,
    // Preserve the exact published numerator for rollups after reloading.
    failures: Option<usize>,
}
#[derive(Serialize, Deserialize)]
struct Snapshot {
    cells: BTreeSet<String>,
    rows: Vec<Row>,
}

impl From<AreaCoverage> for Snapshot {
    fn from(view: AreaCoverage) -> Self {
        Self {
            cells: view.cells,
            rows: view
                .slices
                .into_iter()
                .map(|(k, metrics)| Row {
                    cell: k.cell,
                    carrier: k.carrier,
                    band: k.band,
                    context: k.context,
                    failures: metrics.service.failures,
                    metrics,
                })
                .collect(),
        }
    }
}

/// Commit the caller's transaction even on Delayed to retain the outbox alert.
pub async fn freeze(tx: &mut Tx<'_>, week: NaiveDate, now: DateTime<Utc>) -> Result<State> {
    if week.weekday() != Weekday::Mon {
        return Err(Error::Protocol("Expected Monday".into()));
    }
    let start = week.and_hms_opt(0, 0, 0).unwrap().and_utc() - Duration::hours(8);
    let end = start + Duration::days(7);
    let cutoff = end + Duration::hours(72);
    let due = cutoff + Duration::hours(1);
    if now < due {
        return Ok(State::Early);
    }
    sqlx::query("SELECT pg_advisory_xact_lock(413,$1)")
        .bind(week.num_days_from_ce())
        .execute(&mut **tx)
        .await?;
    if let Some(blocked) =
        sqlx::query_scalar::<_, bool>("SELECT quarantined FROM coverage_releases WHERE week=$1")
            .bind(week)
            .fetch_optional(&mut **tx)
            .await?
    {
        return Ok(if blocked {
            State::Quarantined
        } else {
            State::Published
        });
    }
    // Keep the decision check and all area reads on the same evidence set.
    sqlx::query("LOCK TABLE readings,decisions,verified_facts,pilot_cells IN SHARE MODE")
        .execute(&mut **tx)
        .await?;
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM readings r
          LEFT JOIN decisions d ON d.reading_id=r.id
          WHERE r.captured_at >= $1 AND r.captured_at < $2
            AND (d.state IS NULL OR d.state IN ('pending','flagged')))",
    )
    .bind(start)
    .bind(end)
    .fetch_one(&mut **tx)
    .await?;
    let delayed = pending || now >= due + Duration::minutes(1) ||
        sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT FROM outbox_events WHERE topic='CoverageDelayed' AND business_key=$1)")
            .bind(week.to_string()).fetch_one(&mut **tx).await?;
    if delayed {
        outbox::publish(
            tx,
            "CoverageDelayed",
            &week.to_string(),
            &serde_json::json!({"version":1,"week":week}),
        )
        .await?;
        if pending {
            return Ok(State::Delayed);
        }
    }
    let mut roster = BTreeMap::<String, Vec<String>>::new();
    for cell in sqlx::query_scalar::<_, String>("SELECT cell FROM pilot_cells")
        .fetch_all(&mut **tx)
        .await?
    {
        let area = cell
            .parse()
            .ok()
            .and_then(parent_area)
            .ok_or_else(|| Error::Protocol("Invalid pilot cell".into()))?;
        roster.entry(area.to_string()).or_default().push(cell);
    }
    let mut public = BTreeMap::new();
    let mut sampled = BTreeSet::new();
    for (area, cells) in roster {
        let facts = verified_for_area_week(&mut **tx, &area, week).await?;
        let refs: Vec<_> = cells.iter().map(String::as_str).collect();
        let mut view = AreaCoverage::build(&area, week, &refs, &facts)
            .ok_or_else(|| Error::Protocol("Invalid roster".into()))?;
        sampled.append(&mut view.sampled);
        public.insert(area, Snapshot::from(view));
    }
    let digest = keccak256(&serde_json::json!({"week":week,"areas":public}))
        .map_err(|e| Error::Encode(e.into()))?;
    sqlx::query(
        "INSERT INTO coverage_releases(week,id,version,method,cutoff,generated_at,digest,delayed)
         VALUES ($1,$2,1,'visible-slices-v1',$3,$4,$5,$6)",
    )
    .bind(week)
    .bind(Uuid::new_v4())
    .bind(cutoff)
    .bind(now)
    .bind(digest)
    .bind(delayed)
    .execute(&mut **tx)
    .await?;
    for (area, snapshot) in public {
        sqlx::query("INSERT INTO slice_metrics VALUES ($1,$2,$3)")
            .bind(week)
            .bind(area)
            .bind(Json(snapshot))
            .execute(&mut **tx)
            .await?;
    }
    for (cell, carrier) in sampled {
        sqlx::query("INSERT INTO sampling_gaps VALUES ($1,$2,$3)")
            .bind(week)
            .bind(cell)
            .bind(carrier)
            .execute(&mut **tx)
            .await?;
    }
    Ok(State::Published)
}

pub async fn quarantine(tx: &mut Tx<'_>, week: NaiveDate) -> Result<()> {
    sqlx::query_scalar::<_, bool>(
        "UPDATE coverage_releases SET quarantined=true WHERE week=$1 RETURNING quarantined",
    )
    .bind(week)
    .fetch_one(&mut **tx)
    .await?;
    Ok(())
}
pub async fn manifest(tx: &mut Tx<'_>, week: NaiveDate) -> Result<Option<Manifest>> {
    sqlx::query_as("SELECT * FROM coverage_releases WHERE week=$1 AND NOT quarantined")
        .bind(week)
        .fetch_optional(&mut **tx)
        .await
}
pub async fn released_area(
    tx: &mut Tx<'_>,
    week: NaiveDate,
    area: &str,
) -> Result<Option<AreaCoverage>> {
    let Some(Json(snapshot))=sqlx::query_scalar::<_,Json<Snapshot>>("SELECT snapshot FROM slice_metrics JOIN coverage_releases USING(week) WHERE week=$1 AND area=$2 AND NOT quarantined").bind(week).bind(area).fetch_optional(&mut **tx).await? else{return Ok(None)};
    let sampled = sqlx::query_as::<_, (String, String)>(
        "SELECT cell,carrier FROM sampling_gaps WHERE week=$1 AND cell=ANY($2)",
    )
    .bind(week)
    .bind(snapshot.cells.iter().collect::<Vec<_>>())
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .collect();
    let slices = snapshot
        .rows
        .into_iter()
        .map(|mut row| {
            row.metrics.service.failures = row.failures;
            (
                SliceKey {
                    week,
                    cell: row.cell,
                    carrier: row.carrier,
                    band: row.band,
                    context: row.context,
                },
                row.metrics,
            )
        })
        .collect();
    Ok(Some(AreaCoverage {
        week,
        cells: snapshot.cells,
        slices,
        sampled,
    }))
}

/// The maintenance loop ticks once per minute. Retry blocked weeks even after
/// the next Thursday, and catch up from the last publication after downtime.
pub async fn maintain(db: &sqlx::PgPool, now: DateTime<Utc>) -> Result<()> {
    let weeks = due_weeks(db, now).await?;
    for week in weeks {
        let mut tx = db.begin().await?;
        let state = freeze(&mut tx, week, now).await?;
        tx.commit().await?;
        if state == State::Delayed {
            eprintln!("coverage publication waiting for decisions for {week}");
        }
    }
    Ok(())
}

pub async fn due_weeks<'e>(
    db: impl sqlx::PgExecutor<'e>,
    now: DateTime<Utc>,
) -> Result<Vec<NaiveDate>> {
    let latest = crate::platform::policy::manila_week(now - Duration::hours(241));
    sqlx::query_scalar(
        "SELECT $1::date
         UNION SELECT (payload->>'week')::date FROM outbox_events e
         WHERE topic='CoverageDelayed' AND NOT EXISTS
         (SELECT FROM coverage_releases WHERE week=(e.payload->>'week')::date)
         UNION SELECT generate_series(max(week)::timestamp + interval '7 days',
             $1::date::timestamp,interval '7 days')::date FROM coverage_releases",
    )
    .bind(latest)
    .fetch_all(db)
    .await
}
