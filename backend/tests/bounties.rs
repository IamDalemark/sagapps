mod support;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use sagapps::modules::bounties::{
    OfferError, PublishOffer, candidates, exclude_cell, fund_budget, publish,
};
use sqlx::PgPool;
use tokio::sync::Mutex;
use uuid::Uuid;

static TESTS: Mutex<()> = Mutex::const_new(());

async fn reset(db: &PgPool) {
    sqlx::query(
        "TRUNCATE offer_matches, bonus_evaluations, bonus_reservations, offer_rosters,
         offers, bounty_exclusions, pilot_enrollments, sampling_gaps, slice_metrics,
         coverage_releases RESTART IDENTITY CASCADE",
    )
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE bounty_budgets SET funded_micro_sgp=0, reserved_micro_sgp=0, committed_micro_sgp=0
         WHERE id='pilot-v1'",
    )
    .execute(db)
    .await
    .unwrap();
}

async fn seed_account(db: &PgPool, enroll_slot: Option<i16>) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO accounts(id,email,password_hash,verified_at) VALUES ($1,$2,'fixture',now())",
    )
    .bind(id)
    .bind(format!("{id}@example.test"))
    .execute(db)
    .await
    .unwrap();
    if let Some(slot) = enroll_slot {
        sqlx::query("INSERT INTO pilot_enrollments(account_id,slot) VALUES ($1,$2)")
            .bind(id)
            .bind(slot)
            .execute(db)
            .await
            .unwrap();
    }
    id
}

#[tokio::test]
async fn rotates_least_recently_featured_cells_with_empty_baseline_and_excludes_unsafe_and_sampled()
{
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    reset(&db).await;
    let operator = seed_account(&db, None).await;
    let now: DateTime<Utc> = "2026-12-14T00:00:00Z".parse().unwrap();

    let mut tx = db.begin().await.unwrap();
    fund_budget(&mut tx, operator, 600_000_000, "pilot seed")
        .await
        .unwrap();
    let initial = candidates(&mut tx, now, None).await.unwrap();
    // 4 pilot cells * 3 carriers = 12 pairs, sorted by H3 index then carrier on empty baseline.
    assert_eq!(initial.len(), 12);
    assert_eq!(initial[0].cell, "8868752007fffff");
    assert_eq!(initial[0].carrier, "DITO");
    assert_eq!(initial[0].baseline_week, None);

    // Exclude an unsafe cell with a reason.
    exclude_cell(
        &mut tx,
        operator,
        "8868752007fffff",
        "Unsafe highway shoulder",
    )
    .await
    .unwrap();
    let err = publish(
        &mut tx,
        operator,
        PublishOffer::new("8868752007fffff", "Globe", now),
        now,
    )
    .await
    .unwrap_err();
    assert_eq!(err, OfferError::ExcludedCell);

    let after_exclude = candidates(&mut tx, now, None).await.unwrap();
    assert_eq!(after_exclude.len(), 9);
    assert_eq!(after_exclude[0].cell, "886875202bfffff");

    // Feature 886875202bfffff / DITO: rotation moves 886875202bfffff behind never-featured cells.
    publish(
        &mut tx,
        operator,
        PublishOffer::new("886875202bfffff", "DITO", now),
        now,
    )
    .await
    .unwrap();
    let rotated = candidates(&mut tx, now + Duration::hours(1), None)
        .await
        .unwrap();
    assert_eq!(rotated[0].cell, "8868752039fffff");
    assert_eq!(rotated.last().unwrap().cell, "886875202bfffff");

    // Insert a published coverage release where (8868752039fffff, Smart) is well-sampled.
    let week = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
    sqlx::query(
        "INSERT INTO coverage_releases(week,id,version,method,cutoff,generated_at,digest,delayed)
         VALUES ($1,$2,1,'visible-slices-v1',$3,$3,'0xabc',false)",
    )
    .bind(week)
    .bind(Uuid::new_v4())
    .bind(now)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO sampling_gaps(week,cell,carrier) VALUES ($1,'8868752039fffff','Smart')",
    )
    .bind(week)
    .execute(&mut *tx)
    .await
    .unwrap();

    let after_release = candidates(&mut tx, now + Duration::hours(2), Some(week))
        .await
        .unwrap();
    assert!(
        !after_release
            .iter()
            .any(|c| c.cell == "8868752039fffff" && c.carrier == "Smart")
    );
    let err = publish(
        &mut tx,
        operator,
        PublishOffer::new("8868752039fffff", "Smart", now + Duration::hours(2)),
        now + Duration::hours(2),
    )
    .await
    .unwrap_err();
    assert_eq!(err, OfferError::AlreadySampled);
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn freezes_terms_and_roster_blocks_overlaps_and_refuses_underfunded_offers() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    reset(&db).await;
    let operator = seed_account(&db, None).await;
    let mut enrolled = Vec::new();
    for slot in 1..=5 {
        enrolled.push(seed_account(&db, Some(slot)).await);
    }
    let now: DateTime<Utc> = "2026-12-14T00:00:00Z".parse().unwrap();

    // Underfunded pool (199_999_999 < 200_000_000 default ceiling) must fail.
    {
        let mut tx = db.begin().await.unwrap();
        fund_budget(&mut tx, operator, 199_999_999, "insufficient seed")
            .await
            .unwrap();
        let err = publish(
            &mut tx,
            operator,
            PublishOffer::new("886875202bfffff", "Globe", now),
            now,
        )
        .await
        .unwrap_err();
        assert_eq!(err, OfferError::Underfunded);
        tx.rollback().await.unwrap();
    }

    // Custom ceiling below roster_count * bonus (5 * 2 SGP = 10 SGP) must also fail.
    {
        let mut tx = db.begin().await.unwrap();
        fund_budget(&mut tx, operator, 200_000_000, "full seed")
            .await
            .unwrap();
        let mut offer = PublishOffer::new("886875202bfffff", "Globe", now);
        offer.funding_ceiling_micro_sgp = Some(9_999_999);
        let err = publish(&mut tx, operator, offer, now).await.unwrap_err();
        assert_eq!(err, OfferError::Underfunded);
        tx.rollback().await.unwrap();
    }

    // Fund 200 SGP and publish: terms and 5-member roster freeze at opening.
    let offer = {
        let mut tx = db.begin().await.unwrap();
        fund_budget(&mut tx, operator, 200_000_000, "offer 1 funding")
            .await
            .unwrap();
        let created = publish(
            &mut tx,
            operator,
            PublishOffer::new("886875202bfffff", "Globe", now),
            now,
        )
        .await
        .unwrap();
        assert_eq!(created.bonus_micro_sgp, 2_000_000);
        assert_eq!(created.funding_ceiling_micro_sgp, 200_000_000);
        assert_eq!(created.starts_at, now);
        assert_eq!(created.ends_at, now + Duration::days(7));
        assert_eq!(created.policy_version, "pilot-v1");
        assert_eq!(created.roster_count, 5);
        tx.commit().await.unwrap();
        created
    };

    // Enroll a 6th contributor after opening: frozen roster must remain 5.
    let late_joiner = seed_account(&db, Some(6)).await;
    let roster_accounts: Vec<Uuid> =
        sqlx::query_scalar("SELECT account_id FROM offer_rosters WHERE offer_id=$1 ORDER BY slot")
            .bind(offer.id)
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(roster_accounts, enrolled);
    assert!(!roster_accounts.contains(&late_joiner));

    // Overlapping offer for same cell+carrier must be blocked; exhausted budget also blocks new offers.
    {
        let mut tx = db.begin().await.unwrap();
        let err = publish(
            &mut tx,
            operator,
            PublishOffer::new("886875202bfffff", "Globe", now + Duration::days(1)),
            now + Duration::days(1),
        )
        .await
        .unwrap_err();
        assert_eq!(err, OfferError::Overlap);

        let err = publish(
            &mut tx,
            operator,
            PublishOffer::new("886875202bfffff", "Smart", now + Duration::days(1)),
            now + Duration::days(1),
        )
        .await
        .unwrap_err();
        assert_eq!(err, OfferError::Underfunded);

        fund_budget(&mut tx, operator, 200_000_000, "offer 2 funding")
            .await
            .unwrap();
        // Same cell, different carrier succeeds; same carrier starting exactly at ends_at succeeds.
        publish(
            &mut tx,
            operator,
            PublishOffer::new("886875202bfffff", "Smart", now + Duration::days(1)),
            now + Duration::days(1),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }
}
