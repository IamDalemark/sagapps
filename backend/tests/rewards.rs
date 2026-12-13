mod support;

use sagapps::modules::rewards::ledger::{self, CreditState};
use sqlx::Acquire;

#[tokio::test]
async fn ledger_conserves_units_and_keeps_unfunded_obligations_visible() {
    let db = support::database().await;
    let mut tx = db.begin().await.unwrap();
    let budget = "budget:test-base";
    let credit = ledger::record_credit(&mut tx, "test:reading-1:base", budget, 60)
        .await
        .unwrap();
    assert_eq!(
        ledger::credit_state(&mut tx, credit).await.unwrap(),
        CreditState::AwaitingFunding
    );
    assert!(!ledger::fund_credit(&mut tx, credit).await.unwrap());
    let error = ledger::record_credit(&mut tx, "test:reading-1:base", budget, 60).await;
    assert!(error.is_err());
    let fund = ledger::fund_budget(&mut tx, "test:fund-base", budget, 100)
        .await
        .unwrap();
    assert!(ledger::fund_credit(&mut tx, credit).await.unwrap());
    assert!(ledger::fund_credit(&mut tx, credit).await.unwrap());
    assert_eq!(
        ledger::credit_state(&mut tx, credit).await.unwrap(),
        CreditState::Payable
    );
    assert_eq!(ledger::balance(&mut tx, budget).await.unwrap(), 40);
    assert!(
        ledger::correct(&mut tx, fund, "test:invalid-correction", "spent budget")
            .await
            .is_err()
    );
    let posting = sqlx::query_scalar("SELECT funding_entry FROM reward_credits WHERE id=$1")
        .bind(credit)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let correction = ledger::correct(
        &mut tx,
        posting,
        "test:correction",
        "duplicate fixture credit",
    )
    .await
    .unwrap();
    assert!(
        ledger::correct(
            &mut tx,
            posting,
            "test:other-correction",
            "duplicate correction"
        )
        .await
        .is_err()
    );
    assert_eq!(
        ledger::credit_state(&mut tx, credit).await.unwrap(),
        CreditState::Reversed
    );
    assert_eq!(ledger::balance(&mut tx, budget).await.unwrap(), 100);
    let parent: uuid::Uuid = sqlx::query_scalar("SELECT corrects FROM ledger_entries WHERE id=$1")
        .bind(correction)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(parent, posting);
    let balanced: bool = sqlx::query_scalar("SELECT sum(balance_micro_sgp)=0 FROM ledger_accounts")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert!(balanced);
    let mut savepoint = tx.begin().await.unwrap();
    assert!(
        sqlx::query("UPDATE ledger_entries SET amount_micro_sgp=1 WHERE id=$1")
            .bind(fund)
            .execute(&mut *savepoint)
            .await
            .is_err()
    );
    savepoint.rollback().await.unwrap();
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn ledger_rejects_overflow_without_applying_partial_postings() {
    let db = support::database().await;
    let mut tx = db.begin().await.unwrap();
    let budget = "budget:test-max";
    ledger::fund_budget(&mut tx, "test:max", budget, i64::MAX)
        .await
        .unwrap();
    assert!(
        ledger::fund_budget(&mut tx, "test:overflow", budget, 1)
            .await
            .is_err()
    );
    assert_eq!(ledger::balance(&mut tx, budget).await.unwrap(), i64::MAX);
    assert!(
        ledger::fund_budget(&mut tx, "test:negative", budget, -1)
            .await
            .is_err()
    );
    assert!(
        ledger::fund_budget(&mut tx, "test:duplicate", budget, 1)
            .await
            .is_err()
    );
    let balanced: bool = sqlx::query_scalar("SELECT sum(balance_micro_sgp)=0 FROM ledger_accounts")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert!(balanced);
    tx.rollback().await.unwrap();
}

mod awards {
    use chrono::{DateTime, Duration, Utc};
    use sagapps::{
        modules::rewards::{AwardEvent, observe},
        platform::policy::manila_week,
    };
    use sqlx::{Postgres, Transaction};
    use uuid::Uuid;

    const CELLS: [&str; 2] = ["886875202bfffff", "8868752039fffff"];

    async fn fact(
        tx: &mut Transaction<'_, Postgres>,
        owner: Uuid,
        at: DateTime<Utc>,
        cell: &str,
        carrier: &str,
        band: i16,
    ) -> Uuid {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO readings(id,account_id,installation_id,captured_at,received_at,cell,area,
             carrier,context,band,outcome,digest,payload,signature)
             VALUES ($1,$2,$2,$3,$3,$4,'876875202ffffff',$5,'indoor',$6,'no_service','fixture','{}','x')",
        ).bind(id).bind(owner).bind(at).bind(cell).bind(carrier).bind(band)
            .execute(&mut **tx).await.unwrap();
        sqlx::query("INSERT INTO decisions VALUES ($1,'verified','fixture',$2,1,$2)")
            .bind(id)
            .bind(at)
            .execute(&mut **tx)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO verified_facts(reading_id,evidence_handle,account_id,digest,captured_at,decided_at,
             area,week,cell,carrier,band,context,consent_revision,policy_version,field_mask,service_available)
             SELECT id,$2,account_id,digest,captured_at,captured_at,area,$3,cell,carrier,band,context,
             1,'pilot-v1',1,false FROM readings WHERE id=$1",
        ).bind(id).bind(Uuid::new_v4()).bind(manila_week(at)).execute(&mut **tx).await.unwrap();
        id
    }

    async fn decisions(
        tx: &mut Transaction<'_, Postgres>,
        reading: Uuid,
    ) -> Vec<(String, String, Option<i64>)> {
        sqlx::query_as(
            "SELECT kind,reason,amount_micro_sgp FROM earning_decisions
             LEFT JOIN reward_credits ON credit_id=reward_credits.id
             WHERE reading_id=$1 ORDER BY kind",
        )
        .bind(reading)
        .fetch_all(&mut **tx)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn joins_both_event_orders_and_pays_bonus_beyond_routine_limit() {
        let db = super::support::database().await;
        let mut tx = db.begin().await.unwrap();
        let owner = Uuid::new_v4();
        sqlx::query("INSERT INTO accounts(id,email,password_hash) VALUES ($1,$2,'fixture')")
            .bind(owner)
            .bind(format!("{owner}@example.test"))
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO installations(id,account_id,public_key) VALUES ($1,$1,$2)")
            .bind(owner)
            .bind(owner.as_bytes().repeat(3)[..33].to_vec())
            .execute(&mut *tx)
            .await
            .unwrap();
        let at: DateTime<Utc> = "2030-01-07T16:01:00Z".parse().unwrap();
        let mut readings = Vec::new();
        for (i, (cell, carrier, band)) in [
            (CELLS[0], "Globe", 0),
            (CELLS[0], "Globe", 0),
            (CELLS[0], "Smart", 0),
            (CELLS[0], "Smart", 1),
            (CELLS[1], "Globe", 0),
            (CELLS[1], "Smart", 0),
        ]
        .into_iter()
        .enumerate()
        {
            let reading = fact(
                &mut tx,
                owner,
                at + Duration::hours(i64::from(band) * 6),
                cell,
                carrier,
                band,
            )
            .await;
            readings.push(reading);
            let (first, second) = if i % 2 == 0 {
                (AwardEvent::Verified, AwardEvent::BonusEvaluated)
            } else {
                (AwardEvent::BonusEvaluated, AwardEvent::Verified)
            };
            if first == AwardEvent::BonusEvaluated {
                record_no_bonus(&mut tx, reading).await;
            }
            observe(&mut tx, first, reading).await.unwrap();
            assert!(decisions(&mut tx, reading).await.is_empty());
            if second == AwardEvent::BonusEvaluated {
                record_no_bonus(&mut tx, reading).await;
            }
            observe(&mut tx, second, reading).await.unwrap();
            observe(&mut tx, first, reading).await.unwrap();
            observe(&mut tx, second, reading).await.unwrap();
            let expected = match i {
                1 => ("routine_slot_used", None),
                5 => ("routine_daily_cap", None),
                _ => ("routine", Some(1_000_000)),
            };
            assert_eq!(
                decisions(&mut tx, reading).await,
                [("base".into(), expected.0.into(), expected.1)]
            );
        }

        let next_day = fact(&mut tx, owner, at + Duration::days(1), CELLS[0], "Globe", 0).await;
        record_no_bonus(&mut tx, next_day).await;
        observe(&mut tx, AwardEvent::BonusEvaluated, next_day)
            .await
            .unwrap();
        observe(&mut tx, AwardEvent::Verified, next_day)
            .await
            .unwrap();
        assert_eq!(decisions(&mut tx, next_day).await[0].2, Some(1_000_000));

        let matched = fact(&mut tx, owner, at, CELLS[0], "Globe", 0).await;
        let offer = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO offers (id,cell,area,carrier,policy_version,bonus_micro_sgp,
             funding_ceiling_micro_sgp,starts_at,ends_at)
             VALUES ($1,$2,'876875202ffffff','Globe','offer-v1',2300000,2300000,$3,$4)",
        )
        .bind(offer)
        .bind(CELLS[0])
        .bind(at)
        .bind(at + Duration::hours(6))
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO bonus_reservations (offer_id,budget_id,reserved_micro_sgp,matched_micro_sgp)
             VALUES ($1,'pilot-v1',2300000,2300000)",
        ).bind(offer).execute(&mut *tx).await.unwrap();
        sqlx::query(
            "INSERT INTO offer_matches(offer_id,account_digest,account_id,reading_id,amount_micro_sgp,policy_version)
             VALUES ($1,$2,$3,$4,2300000,'offer-v1')",
        ).bind(offer).bind(sagapps::modules::identity::erasure::account_digest(owner))
            .bind(owner).bind(matched).execute(&mut *tx).await.unwrap();
        sqlx::query(
            "INSERT INTO bonus_evaluations(reading_id,outcome,offer_id,amount_micro_sgp,policy_version,reason)
             VALUES ($1,'matched',$2,2300000,'offer-v1','matched')",
        ).bind(matched).bind(offer).execute(&mut *tx).await.unwrap();
        observe(&mut tx, AwardEvent::BonusEvaluated, matched)
            .await
            .unwrap();
        observe(&mut tx, AwardEvent::Verified, matched)
            .await
            .unwrap();
        observe(&mut tx, AwardEvent::Verified, matched)
            .await
            .unwrap();
        assert_eq!(
            decisions(&mut tx, matched).await,
            [
                ("base".into(), "matched_base".into(), Some(1_000_000)),
                ("bonus".into(), "matched_bonus".into(), Some(2_300_000)),
            ]
        );
        let credit_id = sqlx::query_scalar(
            "SELECT credit_id FROM earning_decisions WHERE reading_id=$1 AND kind='bonus'",
        )
        .bind(matched)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert_eq!(
            super::ledger::credit_state(&mut tx, credit_id)
                .await
                .unwrap(),
            super::CreditState::Payable
        );
        let routine: i64 =
            sqlx::query_scalar("SELECT count(*) FROM daily_limits WHERE account_id=$1 AND day=$2")
                .bind(owner)
                .bind(at.date_naive() + Duration::days(1))
                .fetch_one(&mut *tx)
                .await
                .unwrap();
        assert_eq!(routine, 4);
        let evidence_matches: bool = sqlx::query_scalar(
            "SELECT bool_and(d.evidence_handle=v.evidence_handle) FROM earning_decisions d
             JOIN verified_facts v USING(reading_id) WHERE d.account_id=$1",
        )
        .bind(owner)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert!(evidence_matches);
        sqlx::query("DELETE FROM readings WHERE id=$1")
            .bind(matched)
            .execute(&mut *tx)
            .await
            .unwrap();
        observe(&mut tx, AwardEvent::Verified, matched)
            .await
            .unwrap();
        assert!(decisions(&mut tx, matched).await.is_empty());
        tx.rollback().await.unwrap();
    }

    async fn record_no_bonus(tx: &mut Transaction<'_, Postgres>, reading: Uuid) {
        sqlx::query(
            "INSERT INTO bonus_evaluations(reading_id,outcome,policy_version,reason)
             VALUES ($1,'none','pilot-v1','no_active_offer')",
        )
        .bind(reading)
        .execute(&mut **tx)
        .await
        .unwrap();
    }
}
