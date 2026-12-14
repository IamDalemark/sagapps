mod support;

use sagapps::modules::rewards::ledger::{self, CreditState};
use sqlx::Acquire;

// Fixtures fund and spend the same issuance and obligation accounts in
// different orders. Isolate fixtures while retaining concurrent reservations.
static FIXTURE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn ledger_conserves_units_and_keeps_unfunded_obligations_visible() {
    let _fixture = FIXTURE.lock().await;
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
    let _fixture = FIXTURE.lock().await;
    let db = support::database().await;
    let mut tx = db.begin().await.unwrap();
    let budget = "budget:test-max";
    // Other integration tests commit balanced postings. Fill only the
    // remaining issuance capacity, then cross the limit by exactly one.
    sqlx::query("INSERT INTO ledger_accounts(key) VALUES('issuance') ON CONFLICT DO NOTHING")
        .execute(&mut *tx)
        .await
        .unwrap();
    let issued: i64 = sqlx::query_scalar(
        "SELECT balance_micro_sgp FROM ledger_accounts WHERE key='issuance' FOR NO KEY UPDATE",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let capacity = i64::MAX + issued;
    ledger::fund_budget(&mut tx, "test:max", budget, capacity)
        .await
        .unwrap();
    assert!(
        ledger::fund_budget(&mut tx, "test:overflow", budget, 1)
            .await
            .is_err()
    );
    assert_eq!(ledger::balance(&mut tx, budget).await.unwrap(), capacity);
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
        let _fixture = super::FIXTURE.lock().await;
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

    #[tokio::test]
    async fn revenue_freezes_members_and_reconciles_both_products() {
        use sagapps::modules::rewards::freeze_revenue;
        let _fixture = super::FIXTURE.lock().await;
        let db = super::support::database().await;
        let mut tx = db.begin().await.unwrap();
        let at: DateTime<Utc> = "2037-01-06T16:01:00Z".parse().unwrap();
        let week = manila_week(at);
        let area = "876875202ffffff";
        sqlx::query("INSERT INTO sales_areas VALUES ($1,true,'pilot-v1') ON CONFLICT DO NOTHING")
            .bind(area)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO sales_catalog(area,week) VALUES ($1,$2) ON CONFLICT DO NOTHING")
            .bind(area)
            .bind(week)
            .execute(&mut *tx)
            .await
            .unwrap();
        let mut owners = vec![];
        for _ in 0..4 {
            let owner = Uuid::new_v4();
            sqlx::query("INSERT INTO accounts(id,email,password_hash,verified_at) VALUES ($1,$2,'fixture',$3)")
                .bind(owner).bind(format!("{owner}@example.test")).bind(at - Duration::days(3)).execute(&mut *tx).await.unwrap();
            sqlx::query("INSERT INTO installations(id,account_id,public_key) VALUES ($1,$1,$2)")
                .bind(owner)
                .bind(owner.as_bytes().repeat(3)[..33].to_vec())
                .execute(&mut *tx)
                .await
                .unwrap();
            owners.push(owner);
        }
        let mut events = vec![];
        for (sku, delay) in [("area-week", 0), ("area-pass", 0), ("area-week", -1)] {
            let event = Uuid::new_v4();
            let now = at + Duration::days(delay);
            sqlx::query("INSERT INTO orders(id,sku,area,week,centavos,policy_version,quoted_at,expires_at,status)
                VALUES ($1,$2,$3,$4,50000,'pilot-v1',$5,$5+interval '10 minutes','confirmed')")
                .bind(event).bind(sku).bind(area).bind(week).bind(now).execute(&mut *tx).await.unwrap();
            sqlx::query("INSERT INTO revenue_events SELECT id,id,area,week,sku,centavos,policy_version,quoted_at FROM orders WHERE id=$1")
                .bind(event).execute(&mut *tx).await.unwrap();
            events.push(event);
        }
        let mut expected = vec![];
        for &owner in &owners[..3] {
            expected.push(fact(&mut tx, owner, at, CELLS[0], "Globe", 0).await);
        }
        let tie = fact(&mut tx, owners[0], at, CELLS[1], "Smart", 1).await;
        expected[0] = expected[0].min(tie);
        fact(
            &mut tx,
            owners[3],
            at + Duration::seconds(1),
            CELLS[0],
            "Globe",
            0,
        )
        .await;
        for (&event, pool, count) in [
            (&events[0], 20_000_000_i64, 3_i64),
            (&events[1], 80_000_000, 3),
            (&events[2], 20_000_000, 0),
        ] {
            freeze_revenue(&mut tx, event).await.unwrap();
            let amounts: Vec<(Uuid, Uuid, i64)> = sqlx::query_as(
                "SELECT account_id,reading_id,amount_micro_sgp FROM earning_decisions d
                 JOIN reward_credits c ON d.credit_id=c.id WHERE revenue_event_id=$1
                 ORDER BY sha256(uuid_send($1)||uuid_send(account_id))",
            )
            .bind(event)
            .fetch_all(&mut *tx)
            .await
            .unwrap();
            assert_eq!(amounts.len() as i64, count);
            for (rank, (owner, reading, amount)) in amounts.iter().enumerate() {
                assert_eq!(
                    *reading,
                    expected[owners.iter().position(|x| x == owner).unwrap()]
                );
                assert_eq!(
                    *amount,
                    pool / count + i64::from((rank as i64) < pool % count)
                );
            }
            let unallocated: i64 = sqlx::query_scalar(
                "SELECT unallocated_micro_sgp FROM revenue_pools WHERE event_id=$1",
            )
            .bind(event)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
            assert_eq!(unallocated + amounts.iter().map(|x| x.2).sum::<i64>(), pool);
        }
        fact(
            &mut tx,
            owners[3],
            at - Duration::hours(25),
            CELLS[0],
            "Globe",
            0,
        )
        .await;
        for event in events {
            freeze_revenue(&mut tx, event).await.unwrap();
            let added: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM earning_decisions
                 WHERE revenue_event_id=$1 AND account_id=$2)",
            )
            .bind(event)
            .bind(owners[3])
            .fetch_one(&mut *tx)
            .await
            .unwrap();
            assert!(!added);
        }
        tx.rollback().await.unwrap();
    }
}

mod settlement {
    use chrono::{Duration, Utc};
    use sagapps::modules::rewards::{confirm, expire_due, ledger, release, reserve};
    use uuid::Uuid;

    #[tokio::test]
    async fn holds_serialize_keep_evidence_and_confirm_once() {
        let _fixture = super::FIXTURE.lock().await;
        let db = super::support::database().await;
        let mut tx = db.begin().await.unwrap();
        let owner = Uuid::new_v4();
        let evidence = Uuid::new_v4();
        let budget = format!("budget:{owner}");
        sqlx::query("INSERT INTO accounts(id,email,password_hash) VALUES($1,$2,'fixture')")
            .bind(owner)
            .bind(format!("{owner}@example.test"))
            .execute(&mut *tx)
            .await
            .unwrap();
        ledger::fund_budget(&mut tx, &format!("fund/{owner}"), &budget, 100)
            .await
            .unwrap();
        let credit = ledger::record_credit(&mut tx, &format!("base/{evidence}"), &budget, 100)
            .await
            .unwrap();
        sqlx::query("INSERT INTO earning_decisions(evidence_handle,account_id,week,kind,reason,policy_version,credit_id)
            VALUES($1,$2,'2080-01-01','base','routine','pilot-v1',$3)")
            .bind(evidence).bind(owner).bind(credit).execute(&mut *tx).await.unwrap();
        let due: chrono::DateTime<Utc> =
            sqlx::query_scalar("SELECT wallet_deadline FROM reward_credits WHERE id=$1")
                .bind(credit)
                .fetch_one(&mut *tx)
                .await
                .unwrap();
        assert!((due - Utc::now()).num_seconds().abs_diff(30 * 86400) < 10);
        let mut trial = sqlx::Acquire::begin(&mut tx).await.unwrap();
        super::assert_expired(&mut trial, credit, due).await;
        trial.rollback().await.unwrap();
        let batch = evidence.as_bytes().repeat(2);
        sqlx::query("INSERT INTO proof_batches(batch_id,decision_day,chain_id,registry,root,frozen_at,state)
            VALUES($1,(SELECT greatest('2100-01-01'::date,max(decision_day)+1) FROM proof_batches),31337,$2,$1,now(),'confirmed')")
            .bind(&batch).bind(vec![1u8;20]).execute(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO proof_references VALUES($1,$2)")
            .bind(evidence)
            .bind(batch)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO wallet_links VALUES($1,$2,1)")
            .bind(owner)
            .bind(format!("0x{}00000000", owner.simple()))
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let mut b = [2; 32];
        b[..16].copy_from_slice(owner.as_bytes());
        let mut first = [1; 32];
        first[..16].copy_from_slice(owner.as_bytes());
        let ids = [credit];
        let (x, y) = tokio::join!(reserve(&db, &ids, first), reserve(&db, &ids, b));
        assert_ne!(x.is_ok(), y.is_ok(), "{x:?} {y:?}");
        let winner = if x.is_ok() { first } else { b };
        reserve(&db, &ids, winner).await.unwrap();
        release(&db, winner, "private epoch cancelled")
            .await
            .unwrap();
        release(&db, winner, "private epoch cancelled")
            .await
            .unwrap();
        let next = if winner == first { b } else { first };
        reserve(&db, &ids, next).await.unwrap();
        let mut tx = db.begin().await.unwrap();
        sqlx::query("UPDATE reward_credits SET wallet_deadline=now()-interval '1 day' WHERE id=$1")
            .bind(credit)
            .execute(&mut *tx)
            .await
            .unwrap();
        expire_due(&mut tx, Utc::now() + Duration::seconds(1))
            .await
            .unwrap();
        assert_eq!(
            ledger::balance(&mut tx, &format!("reserved:{credit}"))
                .await
                .unwrap(),
            100
        );
        tx.rollback().await.unwrap();
        confirm(&db, next, "test-transfer").await.unwrap();
        confirm(&db, next, "test-transfer").await.unwrap();
        assert!(confirm(&db, next, "wrong-transfer").await.is_err());
        assert!(release(&db, next, "too late").await.is_err());
        let mut tx = db.begin().await.unwrap();
        assert_eq!(
            ledger::balance(&mut tx, &format!("paid:{credit}"))
                .await
                .unwrap(),
            100
        );
        assert_eq!(
            ledger::balance(&mut tx, &format!("reserved:{credit}"))
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            ledger::credit_state(&mut tx, credit).await.unwrap(),
            ledger::CreditState::Paid
        );
    }
}

async fn assert_expired(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    credit: uuid::Uuid,
    due: chrono::DateTime<chrono::Utc>,
) {
    sagapps::modules::rewards::expire_due(tx, due)
        .await
        .unwrap();
    assert_eq!(
        ledger::credit_state(tx, credit).await.unwrap(),
        CreditState::Reversed
    );
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT evidence_handle IS NOT NULL FROM earning_decisions WHERE credit_id=$1"
        )
        .bind(credit)
        .fetch_one(&mut **tx)
        .await
        .unwrap()
    );
}

#[tokio::test]
async fn earnings_are_private_and_periods_reconcile_without_identifiers() {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use sha3::{Digest, Sha3_256};
    use tower::ServiceExt;
    use uuid::Uuid;
    let _fixture = FIXTURE.lock().await;
    let db = support::database().await;
    let owner = Uuid::new_v4();
    let token = Uuid::new_v4().to_string();
    let mut tx = db.begin().await.unwrap();
    sqlx::query("INSERT INTO accounts(id,email,password_hash) VALUES($1,$2,'fixture')")
        .bind(owner)
        .bind(format!("{owner}@example.test"))
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO sessions(id,account_id,family_id,authenticated_at,access_hash,refresh_hash) VALUES($1,$1,$1,now(),$2,$3)")
        .bind(owner).bind(Sha3_256::digest(&token).as_slice()).bind(owner.as_bytes().as_slice()).execute(&mut *tx).await.unwrap();
    let credit = ledger::record_credit(
        &mut tx,
        &format!("test/{owner}"),
        &format!("budget:{owner}"),
        6666667,
    )
    .await
    .unwrap();
    sqlx::query("INSERT INTO earning_decisions(evidence_handle,account_id,week,kind,reason,policy_version,credit_id)
        VALUES($1,$1,'2099-01-05','base','routine','pilot-v1',$2),($3,$1,'2099-01-05','base','routine_daily_cap','pilot-v1',NULL)")
        .bind(owner).bind(credit).bind(Uuid::new_v4()).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let app = sagapps::application(db);
    for (path, auth, status) in [
        ("/v1/me/earnings", false, 401),
        ("/v1/me/earnings?account_id=other", true, 400),
        ("/v1/me/earnings?limit=1", true, 200),
        ("/v1/me/earnings", true, 200),
        ("/v1/rewards/periods/2099-01-05", false, 200),
    ] {
        let mut req = Request::get(path);
        if auth {
            req = req.header("Authorization", format!("Bearer {token}"));
        }
        let response = app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), status, "{path}");
        if status != 200 {
            continue;
        }
        let body: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 100000).await.unwrap()).unwrap();
        assert!(!body.to_string().contains(&owner.to_string()));
        if auth {
            assert_eq!(body["wallet_linked"], false);
            assert_eq!(body["totals"]["base"]["open"], "6666667");
            assert_eq!(body["items"][0]["status"], "excluded");
            if path.contains("limit") {
                assert!(body["next_cursor"].is_string());
                continue;
            }
            assert_eq!(body["items"][1]["status"], "awaiting_funding");
            assert!(body["items"][1]["wallet_deadline"].is_string());
            assert_eq!(body["items"][1]["proof_pending"], true);
        } else {
            assert!(
                body["totals"]["base"]["open"]
                    .as_str()
                    .unwrap()
                    .parse::<u64>()
                    .unwrap()
                    >= 6666667
            );
            assert_eq!(body["share_percent"], 20);
            assert!(!body.to_string().contains(&credit.to_string()));
            assert!(body.get("items").is_none());
        }
    }
}
