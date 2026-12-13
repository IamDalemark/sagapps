use crate::platform::policy::parent_area;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};
use std::collections::BTreeSet;
use uuid::Uuid;

pub const DEFAULT_BONUS_MICRO_SGP: i64 = 2_000_000;
pub const DEFAULT_FUNDING_CEILING_MICRO_SGP: i64 = 200_000_000;
pub const DEFAULT_DURATION_DAYS: i64 = 7;
pub const DEFAULT_POLICY_VERSION: &str = "pilot-v1";
pub const DEFAULT_BUDGET_ID: &str = "pilot-v1";

const CARRIERS: [&str; 3] = ["DITO", "Globe", "Smart"];
const ALL_MODALITIES: [&str; 3] = ["no_service", "measured", "signal_only"];

type Tx<'a> = Transaction<'a, Postgres>;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum OfferError {
    #[error("invalid offer parameters")]
    InvalidInput,
    #[error("cell is not enabled in the pilot")]
    UnknownCell,
    #[error("cell is excluded from bounty offers")]
    ExcludedCell,
    #[error("baseline release is unavailable or quarantined")]
    InvalidBaseline,
    #[error("cell and carrier already met sampling threshold")]
    AlreadySampled,
    #[error("offer window overlaps an existing offer")]
    Overlap,
    #[error("insufficient reserved bonus funds")]
    Underfunded,
    #[error("offer not found")]
    NotFound,
    #[error("offer already closed")]
    AlreadyClosed,
    #[error("database error")]
    Database,
}

impl From<sqlx::Error> for OfferError {
    fn from(_: sqlx::Error) -> Self {
        Self::Database
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    pub cell: String,
    pub area: String,
    pub carrier: String,
    pub baseline_week: Option<NaiveDate>,
    pub last_featured_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishOffer {
    pub cell: String,
    pub carrier: String,
    pub starts_at: DateTime<Utc>,
    pub duration_days: Option<i64>,
    pub bonus_micro_sgp: Option<i64>,
    pub funding_ceiling_micro_sgp: Option<i64>,
    pub eligible_modalities: Option<Vec<String>>,
    pub baseline_week: Option<NaiveDate>,
}

impl PublishOffer {
    pub fn new(
        cell: impl Into<String>,
        carrier: impl Into<String>,
        starts_at: DateTime<Utc>,
    ) -> Self {
        Self {
            cell: cell.into(),
            carrier: carrier.into(),
            starts_at,
            duration_days: None,
            bonus_micro_sgp: None,
            funding_ceiling_micro_sgp: None,
            eligible_modalities: None,
            baseline_week: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PublishedOffer {
    pub id: Uuid,
    pub cell: String,
    pub area: String,
    pub carrier: String,
    pub policy_version: String,
    pub bonus_micro_sgp: i64,
    pub funding_ceiling_micro_sgp: i64,
    pub eligible_modalities: Vec<String>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub baseline_week: Option<NaiveDate>,
    pub roster_count: usize,
}

pub async fn fund_budget(
    tx: &mut Tx<'_>,
    actor: Uuid,
    amount_micro_sgp: i64,
    reason: &str,
) -> Result<i64, OfferError> {
    let reason = clean_reason(reason)?;
    if amount_micro_sgp <= 0 {
        return Err(OfferError::InvalidInput);
    }
    let (funded, reserved, committed) = sqlx::query_as::<_, (i64, i64, i64)>(
        "SELECT funded_micro_sgp, reserved_micro_sgp, committed_micro_sgp
         FROM bounty_budgets WHERE id=$1 FOR UPDATE",
    )
    .bind(DEFAULT_BUDGET_ID)
    .fetch_one(&mut **tx)
    .await?;
    let next_funded = funded
        .checked_add(amount_micro_sgp)
        .ok_or(OfferError::InvalidInput)?;
    sqlx::query(
        "UPDATE bounty_budgets SET funded_micro_sgp=$2, updated_at=clock_timestamp() WHERE id=$1",
    )
    .bind(DEFAULT_BUDGET_ID)
    .bind(next_funded)
    .execute(&mut **tx)
    .await?;
    audit(tx, actor, "bounty.budget.fund", reason).await?;
    Ok(next_funded - reserved - committed)
}

pub async fn exclude_cell(
    tx: &mut Tx<'_>,
    actor: Uuid,
    cell: &str,
    reason: &str,
) -> Result<(), OfferError> {
    let reason = clean_reason(reason)?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM pilot_cells WHERE cell=$1)")
        .bind(cell)
        .fetch_one(&mut **tx)
        .await?;
    if !exists {
        return Err(OfferError::UnknownCell);
    }
    sqlx::query(
        "INSERT INTO bounty_exclusions (cell, reason, actor_id)
         VALUES ($1, $2, $3)
         ON CONFLICT (cell) DO UPDATE SET reason=EXCLUDED.reason, actor_id=EXCLUDED.actor_id, excluded_at=clock_timestamp()",
    )
    .bind(cell)
    .bind(reason)
    .bind(actor)
    .execute(&mut **tx)
    .await?;
    audit(tx, actor, &format!("bounty.cell.exclude/{cell}"), reason).await?;
    Ok(())
}

pub async fn candidates(
    tx: &mut Tx<'_>,
    now: DateTime<Utc>,
    baseline_week: Option<NaiveDate>,
) -> Result<Vec<Candidate>, OfferError> {
    let resolved_baseline = resolve_baseline(tx, baseline_week).await?;
    let ends_at = now + Duration::days(DEFAULT_DURATION_DAYS);
    let cells: Vec<(String, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT p.cell, MAX(o.starts_at) AS last_featured
         FROM pilot_cells p
         LEFT JOIN bounty_exclusions x ON x.cell = p.cell
         LEFT JOIN offers o ON o.cell = p.cell
         WHERE x.cell IS NULL
         GROUP BY p.cell
         ORDER BY MAX(o.starts_at) ASC NULLS FIRST, p.cell ASC",
    )
    .fetch_all(&mut **tx)
    .await?;

    let mut out = Vec::new();
    for (cell, last_cell_featured) in cells {
        let Some(area) = cell.parse().ok().and_then(parent_area) else {
            return Err(OfferError::UnknownCell);
        };
        let area = area.to_string();
        for carrier in CARRIERS {
            if let Some(week) = resolved_baseline {
                let sampled: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT FROM sampling_gaps WHERE week=$1 AND cell=$2 AND carrier=$3)",
                )
                .bind(week)
                .bind(&cell)
                .bind(carrier)
                .fetch_one(&mut **tx)
                .await?;
                if sampled {
                    continue;
                }
            }
            if has_overlap(tx, &cell, carrier, now, ends_at).await? {
                continue;
            }
            let last_pair_featured: Option<DateTime<Utc>> = sqlx::query_scalar(
                "SELECT MAX(starts_at) FROM offers WHERE cell=$1 AND carrier=$2",
            )
            .bind(&cell)
            .bind(carrier)
            .fetch_one(&mut **tx)
            .await?;
            out.push((
                last_cell_featured,
                last_pair_featured,
                Candidate {
                    cell: cell.clone(),
                    area: area.clone(),
                    carrier: carrier.to_owned(),
                    baseline_week: resolved_baseline,
                    last_featured_at: last_pair_featured,
                },
            ));
        }
    }
    out.sort_by(|a, b| {
        cmp_opt_time(a.0, b.0)
            .then_with(|| a.2.cell.cmp(&b.2.cell))
            .then_with(|| cmp_opt_time(a.1, b.1))
            .then_with(|| a.2.carrier.cmp(&b.2.carrier))
    });
    Ok(out.into_iter().map(|(_, _, c)| c).collect())
}

pub async fn publish(
    tx: &mut Tx<'_>,
    actor: Uuid,
    input: PublishOffer,
    now: DateTime<Utc>,
) -> Result<PublishedOffer, OfferError> {
    if !CARRIERS.contains(&input.carrier.as_str()) {
        return Err(OfferError::InvalidInput);
    }
    let duration_days = input.duration_days.unwrap_or(DEFAULT_DURATION_DAYS);
    let bonus_micro_sgp = input.bonus_micro_sgp.unwrap_or(DEFAULT_BONUS_MICRO_SGP);
    let funding_ceiling = input
        .funding_ceiling_micro_sgp
        .unwrap_or(DEFAULT_FUNDING_CEILING_MICRO_SGP);
    if !(1..=30).contains(&duration_days) || bonus_micro_sgp <= 0 || funding_ceiling <= 0 {
        return Err(OfferError::InvalidInput);
    }
    let modalities = normalize_modalities(input.eligible_modalities)?;
    let ends_at = input.starts_at + Duration::days(duration_days);

    let cell_exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM pilot_cells WHERE cell=$1)")
            .bind(&input.cell)
            .fetch_one(&mut **tx)
            .await?;
    if !cell_exists {
        return Err(OfferError::UnknownCell);
    }
    let excluded: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM bounty_exclusions WHERE cell=$1)")
            .bind(&input.cell)
            .fetch_one(&mut **tx)
            .await?;
    if excluded {
        return Err(OfferError::ExcludedCell);
    }
    let area = input
        .cell
        .parse()
        .ok()
        .and_then(parent_area)
        .ok_or(OfferError::UnknownCell)?
        .to_string();

    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 501))")
        .bind(format!("{}/{}", input.cell, input.carrier))
        .execute(&mut **tx)
        .await?;

    if has_overlap(tx, &input.cell, &input.carrier, input.starts_at, ends_at).await? {
        return Err(OfferError::Overlap);
    }
    let resolved_baseline = resolve_baseline(tx, input.baseline_week).await?;
    if let Some(week) = resolved_baseline {
        let sampled: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM sampling_gaps WHERE week=$1 AND cell=$2 AND carrier=$3)",
        )
        .bind(week)
        .bind(&input.cell)
        .bind(&input.carrier)
        .fetch_one(&mut **tx)
        .await?;
        if sampled {
            return Err(OfferError::AlreadySampled);
        }
    }

    let roster: Vec<(Uuid, i16)> = sqlx::query_as(
        "SELECT pe.account_id, pe.slot
         FROM pilot_enrollments pe
         JOIN accounts a ON a.id = pe.account_id
         WHERE a.verified_at IS NOT NULL
         ORDER BY pe.slot
         LIMIT 100
         FOR SHARE OF pe",
    )
    .fetch_all(&mut **tx)
    .await?;

    let required_min = (roster.len() as i64)
        .checked_mul(bonus_micro_sgp)
        .ok_or(OfferError::InvalidInput)?;
    if funding_ceiling < required_min {
        return Err(OfferError::Underfunded);
    }

    let (funded, reserved, committed) = sqlx::query_as::<_, (i64, i64, i64)>(
        "SELECT funded_micro_sgp, reserved_micro_sgp, committed_micro_sgp
         FROM bounty_budgets WHERE id=$1 FOR UPDATE",
    )
    .bind(DEFAULT_BUDGET_ID)
    .fetch_one(&mut **tx)
    .await?;
    let available = funded - reserved - committed;
    if available < funding_ceiling {
        return Err(OfferError::Underfunded);
    }
    sqlx::query(
        "UPDATE bounty_budgets
         SET reserved_micro_sgp = reserved_micro_sgp + $2, updated_at = $3
         WHERE id = $1",
    )
    .bind(DEFAULT_BUDGET_ID)
    .bind(funding_ceiling)
    .bind(now)
    .execute(&mut **tx)
    .await?;

    let offer_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO offers (
            id, cell, area, carrier, policy_version, bonus_micro_sgp, funding_ceiling_micro_sgp,
            eligible_modalities, starts_at, ends_at, baseline_week, created_by, created_at
         ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)",
    )
    .bind(offer_id)
    .bind(&input.cell)
    .bind(&area)
    .bind(&input.carrier)
    .bind(DEFAULT_POLICY_VERSION)
    .bind(bonus_micro_sgp)
    .bind(funding_ceiling)
    .bind(&modalities)
    .bind(input.starts_at)
    .bind(ends_at)
    .bind(resolved_baseline)
    .bind(actor)
    .bind(now)
    .execute(&mut **tx)
    .await?;

    for &(account_id, slot) in &roster {
        sqlx::query("INSERT INTO offer_rosters (offer_id, account_id, slot) VALUES ($1,$2,$3)")
            .bind(offer_id)
            .bind(account_id)
            .bind(slot)
            .execute(&mut **tx)
            .await?;
    }

    sqlx::query(
        "INSERT INTO bonus_reservations (offer_id, budget_id, reserved_micro_sgp, created_at)
         VALUES ($1,$2,$3,$4)",
    )
    .bind(offer_id)
    .bind(DEFAULT_BUDGET_ID)
    .bind(funding_ceiling)
    .bind(now)
    .execute(&mut **tx)
    .await?;

    audit(
        tx,
        actor,
        &format!("bounty.offer.publish/{offer_id}"),
        &format!("published gap offer for {} {}", input.cell, input.carrier),
    )
    .await?;

    Ok(PublishedOffer {
        id: offer_id,
        cell: input.cell,
        area,
        carrier: input.carrier,
        policy_version: DEFAULT_POLICY_VERSION.to_owned(),
        bonus_micro_sgp,
        funding_ceiling_micro_sgp: funding_ceiling,
        eligible_modalities: modalities,
        starts_at: input.starts_at,
        ends_at,
        baseline_week: resolved_baseline,
        roster_count: roster.len(),
    })
}

async fn resolve_baseline(
    tx: &mut Tx<'_>,
    requested: Option<NaiveDate>,
) -> Result<Option<NaiveDate>, OfferError> {
    if let Some(week) = requested {
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM coverage_releases WHERE week=$1 AND NOT quarantined)",
        )
        .bind(week)
        .fetch_one(&mut **tx)
        .await?;
        return valid
            .then_some(Some(week))
            .ok_or(OfferError::InvalidBaseline);
    }
    Ok(sqlx::query_scalar(
        "SELECT week FROM coverage_releases WHERE NOT quarantined ORDER BY week DESC LIMIT 1",
    )
    .fetch_optional(&mut **tx)
    .await?)
}

async fn has_overlap(
    tx: &mut Tx<'_>,
    cell: &str,
    carrier: &str,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT FROM offers
            WHERE cell=$1 AND carrier=$2
              AND starts_at < $4
              AND COALESCE(effective_closed_at, ends_at) > $3
        )",
    )
    .bind(cell)
    .bind(carrier)
    .bind(starts_at)
    .bind(ends_at)
    .fetch_one(&mut **tx)
    .await
}

fn normalize_modalities(raw: Option<Vec<String>>) -> Result<Vec<String>, OfferError> {
    let items = match raw {
        Some(list) => list,
        None => return Ok(ALL_MODALITIES.iter().map(|s| (*s).to_owned()).collect()),
    };
    if items.is_empty() {
        return Err(OfferError::InvalidInput);
    }
    let mut set = BTreeSet::new();
    for item in items {
        if !ALL_MODALITIES.contains(&item.as_str()) {
            return Err(OfferError::InvalidInput);
        }
        set.insert(item);
    }
    Ok(set.into_iter().collect())
}

pub(super) fn clean_reason(raw: &str) -> Result<&str, OfferError> {
    let trimmed = raw.trim();
    if !(1..=500).contains(&trimmed.chars().count()) || trimmed.chars().any(char::is_control) {
        return Err(OfferError::InvalidInput);
    }
    Ok(trimmed)
}

pub(super) async fn audit(
    tx: &mut Tx<'_>,
    actor: Uuid,
    action: &str,
    reason: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO operator_audit (id, actor_id, action, reason, policy_version)
         VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(Uuid::new_v4())
    .bind(actor)
    .bind(action)
    .bind(reason)
    .bind(DEFAULT_POLICY_VERSION)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

fn cmp_opt_time(a: Option<DateTime<Utc>>, b: Option<DateTime<Utc>>) -> std::cmp::Ordering {
    match (a, b) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Less,
        (Some(_), None) => std::cmp::Ordering::Greater,
        (Some(x), Some(y)) => x.cmp(&y),
    }
}
