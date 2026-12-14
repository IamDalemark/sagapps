#[path = "support/pilot.rs"]
mod pilot;
mod support;
use chrono::{Duration, Utc};
use pilot::*;
use sagapps::{
    modules::{bounties, coverage::release, rewards, verification},
    platform::policy::{manila_band, manila_week},
};
use serde_json::{Value, json};

#[tokio::test]
async fn guest_consent_offline_replay_and_suppression() {
    exercise(2).await;
}

#[tokio::test]
async fn four_contributors_stay_hidden_across_all_filters() {
    exercise(4).await;
}

#[tokio::test]
async fn five_failures_publish_and_one_order_reconciles() {
    exercise(5).await;
}

async fn exercise(n: usize) {
    let pilot = Pilot::new().await;
    let db = &pilot.db;
    let app = sagapps::application(db.clone());
    let guest = call(&app, "GET", "/map/areas", None, None, 200).await;
    assert!(
        guest["areas"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["area"] == AREA)
    );
    let at = Utc::now() - Duration::hours(1);
    let week = manila_week(at);
    let mut phones = Vec::new();
    for _ in 0..n {
        let phone = Device::seed(db).await;
        phone.consent(&app, 0, true).await;
        phones.push(phone);
    }
    if n == 5 {
        let mut tx = db.begin().await.unwrap();
        let actor = phones[0].account;
        bounties::fund_budget(&mut tx, actor, 200_000_000, "synthetic journey")
            .await
            .unwrap();
        let offer = bounties::publish(
            &mut tx,
            actor,
            bounties::PublishOffer::new(CELL, "Globe", at),
            at,
        )
        .await
        .unwrap();
        assert_eq!(offer.roster_count, n);
        tx.commit().await.unwrap();
    }
    for phone in &phones {
        let body = phone.offline(at);
        let first = call(
            &app,
            "POST",
            "/readings",
            Some(&phone.token),
            Some(body.clone()),
            200,
        )
        .await;
        assert_eq!(first["items"][0]["status"], "accepted", "{first}");
        assert_eq!(
            first,
            call(
                &app,
                "POST",
                "/readings",
                Some(&phone.token),
                Some(body),
                200
            )
            .await
        );
    }
    let clock = clock(Utc::now());
    for _ in 0..2 {
        while verification::process_next(db, clock.as_ref())
            .await
            .unwrap()
        {}
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM verified_facts")
                .fetch_one(db)
                .await
                .unwrap(),
            n as i64
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM outbox_events WHERE topic='ReadingVerified'"
            )
            .fetch_one(db)
            .await
            .unwrap(),
            n as i64
        );
        replay(db).await;
    }
    if n == 2 {
        phones[0].consent(&app, 1, false).await;
        let rejected = call(
            &app,
            "POST",
            "/readings",
            Some(&phones[0].token),
            Some(phones[0].offline(at)),
            200,
        )
        .await;
        assert_eq!(rejected["items"][0]["status"], "rejected");
    }
    // Monday midnight in Manila plus seven days and the 73-hour release delay.
    let due = week.and_hms_opt(17, 0, 0).unwrap().and_utc() + Duration::days(9);
    let mut tx = db.begin().await.unwrap();
    assert_eq!(
        release::freeze(&mut tx, week, due).await.unwrap(),
        release::State::Published
    );
    tx.commit().await.unwrap();
    let mut seen = 0;
    for carrier in ["Globe", "Smart", "DITO"] {
        for band in ["", "&band=0", "&band=1", "&band=2", "&band=3"] {
            for context in [
                "",
                "&context=unknown",
                "&context=indoor",
                "&context=outdoor",
            ] {
                for metric in [
                    "service",
                    "download",
                    "upload",
                    "latency",
                    "lte_rsrp",
                    "nr_ss_rsrp",
                ] {
                    let path = format!(
                        "/map/cells?area={AREA}&week={week}&carrier={carrier}{band}{context}&metric={metric}"
                    );
                    let data = call(&app, "GET", &path, None, None, 200).await;
                    let cells = data["cells"].as_array().unwrap();
                    assert_eq!(cells.len(), 2);
                    for row in cells {
                        let visible = n == 5
                            && row["cell"] == CELL
                            && carrier == "Globe"
                            && (band.is_empty() || band == format!("&band={}", manila_band(at)))
                            && (context.is_empty() || context == "&context=unknown");
                        let selected = &row["selected"];
                        if visible && metric == "service" {
                            assert_eq!(selected["status"], "observed_dead_zone");
                            assert_eq!(selected["value"], 100.0);
                            assert_eq!(selected["count"], 5);
                            seen += 1;
                        } else {
                            assert!(
                                selected["count"].is_null() && selected["value"].is_null(),
                                "{path} {row}"
                            );
                        }
                        if !visible {
                            assert_eq!(row["unknown"], true);
                            assert_suppressed(&row["metrics"]);
                        }
                    }
                }
            }
        }
    }
    assert_eq!(seen, if n == 5 { 4 } else { 0 });
    if n == 5 {
        purchase(&pilot, &phones, week, due).await;
    }
    pilot.close().await;
}

fn assert_suppressed(value: &Value) {
    if let Some(fields) = value.as_object() {
        for (key, field) in fields {
            if key == "count" || key == "value" {
                assert!(field.is_null(), "{value}");
            }
            assert_suppressed(field);
        }
    }
}

async fn purchase(
    pilot: &Pilot,
    phones: &[Device],
    week: chrono::NaiveDate,
    due: chrono::DateTime<Utc>,
) {
    use sagapps::modules::{buyer_access, reports};
    let db = &pilot.db;
    let operator = Device::seed(db).await;
    let buyer = Device::seed(db).await;
    sqlx::query("INSERT INTO role_grants(account_id,role) VALUES($1,'operator'),($2,'buyer')")
        .bind(operator.account)
        .bind(buyer.account)
        .execute(db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO sales_areas VALUES($1,true,'pilot-v1')")
        .bind(AREA)
        .execute(db)
        .await
        .unwrap();
    let time = clock(due);
    let app = sagapps::platform::http::api(
        buyer_access::routes_with_clock(time.clone())
            .merge(reports::routes_with_clock(time.clone()))
            .merge(rewards::routes())
            .with_state(db.clone()),
    );
    let digest: String = sqlx::query_scalar("SELECT digest FROM coverage_releases WHERE week=$1")
        .bind(week)
        .fetch_one(db)
        .await
        .unwrap();
    call(
        &app,
        "POST",
        "/admin/sales/catalog",
        Some(&operator.token),
        Some(json!({"area":AREA,"week":week,"expected_digest":digest,"enabled":true})),
        200,
    )
    .await;
    let token = Some(buyer.token.as_str());
    let quote = call(
        &app,
        "POST",
        "/orders",
        token,
        Some(json!({"area":AREA,"week":week,"sku":"area-week"})),
        200,
    )
    .await;
    assert_eq!(quote["centavos"], 50_000);
    let path = format!("/orders/{}/simulate", quote["id"].as_str().unwrap());
    for _ in 0..2 {
        let result = call(
            &app,
            "POST",
            &path,
            token,
            Some(json!({"result":"success"})),
            200,
        )
        .await;
        assert_eq!(result["status"], "confirmed");
    }
    call(
        &app,
        "POST",
        "/reports",
        token,
        Some(json!({"area":"876875202ffffff","week":week})),
        403,
    )
    .await;
    let report = call(
        &app,
        "POST",
        "/reports",
        token,
        Some(json!({"area":AREA,"week":week})),
        201,
    )
    .await;
    let id = report["id"].as_str().unwrap();
    let detail = call(&app, "GET", &format!("/reports/{id}"), token, None, 200).await;
    let dead = &detail["report"]["dead_zones"][0];
    assert_eq!(dead["cell"], CELL, "{detail}");
    assert_eq!(dead["observation_count"], 5);
    assert_eq!(dead["failure_percent"], 100.0);
    let csv = call(&app, "GET", &format!("/reports/{id}/csv"), token, None, 200).await;
    assert!(csv.as_str().unwrap().contains(&format!("{CELL},Globe,{},unknown,service_failure_pct,percent,100.0,5,limited_evidence,observed_dead_zone",dead["band"])),"{csv}");
    for _ in 0..2 {
        while verification::process_next(db, time.as_ref()).await.unwrap() {}
        while bounties::process_next(db).await.unwrap() {}
        for kind in [
            rewards::AwardEvent::BonusEvaluated,
            rewards::AwardEvent::Verified,
        ] {
            while rewards::process_next(db, kind).await.unwrap() {}
        }
        while rewards::process_revenue_next(db).await.unwrap() {}
        for phone in phones {
            let view = call(&app, "GET", "/me/earnings", Some(&phone.token), None, 200).await;
            for (kind, amount) in [
                ("base", "1000000"),
                ("bonus", "2000000"),
                ("revenue", "4000000"),
            ] {
                assert_eq!(view["totals"][kind]["open"], amount, "{view}");
                assert_eq!(view["totals"][kind]["paid"], "0");
                assert_eq!(view["totals"][kind]["reserved"], "0");
            }
        }
        let totals = call(
            &app,
            "GET",
            &format!("/rewards/periods/{week}"),
            None,
            None,
            200,
        )
        .await;
        assert_eq!(totals["revenue"]["orders"], 1);
        assert_eq!(totals["revenue"]["distributed"], "20000000");
        assert_eq!(totals["totals"]["base"]["open"], "5000000");
        assert_eq!(totals["totals"]["bonus"]["open"], "10000000");
        assert_eq!(totals["totals"]["revenue"]["open"], "20000000");
        replay(db).await;
    }
}
