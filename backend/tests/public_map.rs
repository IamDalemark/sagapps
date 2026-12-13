mod support;

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use sagapps::modules::coverage::release::{State, freeze, quarantine};
use sagapps::platform::policy::{manila_band, manila_week};
use serde_json::Value;
use sqlx::PgPool;
use tokio::sync::Mutex;
use tower::ServiceExt;
use uuid::Uuid;

static TESTS: Mutex<()> = Mutex::const_new(());

async fn reset(db: &PgPool) {
    sqlx::query(
        "TRUNCATE sampling_gaps, slice_metrics, coverage_releases,
         outbox_deliveries, outbox_events, verified_facts, decisions, readings,
         installations, accounts RESTART IDENTITY CASCADE",
    )
    .execute(db)
    .await
    .unwrap();
}

fn unique_pubkey(id: Uuid) -> Vec<u8> {
    std::iter::once(2u8)
        .chain(id.as_bytes().iter().copied())
        .chain(id.as_bytes().iter().copied())
        .take(33)
        .collect()
}

async fn seed_outages(
    db: &PgPool,
    cell: &str,
    area: &str,
    carrier: &str,
    captured_at: DateTime<Utc>,
    count: usize,
) {
    let band = manila_band(captured_at) as i16;
    let week = manila_week(captured_at);
    for _ in 0..count {
        let reading_id = Uuid::new_v4();
        let account_id = Uuid::new_v4();
        let inst_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO accounts(id,email,password_hash,verified_at) VALUES ($1,$2,'fixture',now())",
        )
        .bind(account_id)
        .bind(format!("{account_id}@example.test"))
        .execute(db)
        .await
        .unwrap();
        sqlx::query("INSERT INTO installations(id,account_id,public_key) VALUES ($1,$2,$3)")
            .bind(inst_id)
            .bind(account_id)
            .bind(unique_pubkey(inst_id))
            .execute(db)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO readings(id,account_id,installation_id,captured_at,received_at,cell,area,carrier,context,band,outcome,digest,payload,signature)
             VALUES ($1,$2,$3,$4,$4,$5,$6,$7,'unknown',$8,'no_service',$9,'{}',$10)",
        )
        .bind(reading_id)
        .bind(account_id)
        .bind(inst_id)
        .bind(captured_at)
        .bind(cell)
        .bind(area)
        .bind(carrier)
        .bind(band)
        .bind(format!("{:064x}", reading_id.as_u128()))
        .bind(vec![0u8; 64])
        .execute(db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO decisions(reading_id,state,reason,deadline,revision,decided_at)
             VALUES ($1,'verified','independent_corroboration',$2,2,$3)",
        )
        .bind(reading_id)
        .bind(captured_at + Duration::hours(72))
        .bind(captured_at + Duration::minutes(5))
        .execute(db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO verified_facts(reading_id,evidence_handle,account_id,digest,captured_at,decided_at,
                area,week,cell,carrier,band,context,consent_revision,policy_version,field_mask,service_available)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'unknown',1,'pilot-v1',1,false)",
        )
        .bind(reading_id)
        .bind(Uuid::new_v4())
        .bind(account_id)
        .bind(format!("{:064x}", reading_id.as_u128()))
        .bind(captured_at)
        .bind(captured_at + Duration::minutes(5))
        .bind(area)
        .bind(week)
        .bind(cell)
        .bind(carrier)
        .bind(band)
        .execute(db)
        .await
        .unwrap();
    }
}

async fn get_public(
    app: &axum::Router,
    uri: &str,
    if_none_match: Option<&str>,
) -> (StatusCode, Option<String>, String, Value) {
    let mut builder = Request::builder().method("GET").uri(format!("/v1{uri}"));
    if let Some(tag) = if_none_match {
        builder = builder.header(header::IF_NONE_MATCH, tag);
    }
    let res = app
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let etag = res
        .headers()
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = to_bytes(res.into_body(), 131_072).await.unwrap();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, etag, raw, json)
}

#[tokio::test]
async fn anonymous_map_validates_filters_varies_etags_and_hides_private_or_sparse_data() {
    let _guard = TESTS.lock().await;
    let db = support::database().await;
    reset(&db).await;

    let area = "876875203ffffff";
    let cell_dead = "8868752039fffff";
    let cell_sparse = "886875203bfffff";
    let week1 = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    let week2 = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
    let cap1: DateTime<Utc> = "2026-12-14T02:00:00Z".parse().unwrap();
    let cap2: DateTime<Utc> = "2026-12-21T02:00:00Z".parse().unwrap();

    // 5 failures in cell_dead (visible dead zone), 4 failures in cell_sparse (must stay unknown).
    seed_outages(&db, cell_dead, area, "Globe", cap1, 5).await;
    seed_outages(&db, cell_sparse, area, "Globe", cap1, 4).await;
    seed_outages(&db, cell_dead, area, "Smart", cap2, 5).await;

    let due: DateTime<Utc> = "2026-12-31T17:00:00Z".parse().unwrap();
    {
        let mut tx = db.begin().await.unwrap();
        assert_eq!(freeze(&mut tx, week1, due).await.unwrap(), State::Published);
        assert_eq!(freeze(&mut tx, week2, due).await.unwrap(), State::Published);
        tx.commit().await.unwrap();
    }

    let app = sagapps::application(db.clone());

    // Anonymous areas endpoint lists pilot areas, carriers, and released weeks with ETag.
    let (st, areas_etag, raw_areas, areas_json) = get_public(&app, "/map/areas", None).await;
    assert_eq!(st, StatusCode::OK);
    let areas_etag = areas_etag.unwrap();
    assert_eq!(areas_json["latest_week"], "2026-12-21");
    assert!(
        areas_json["areas"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["area"] == area && a["cell_count"] == 2)
    );
    assert!(!raw_areas.contains("account_id"));

    let (st_304, _, _, _) = get_public(&app, "/map/areas", Some(&areas_etag)).await;
    assert_eq!(st_304, StatusCode::NOT_MODIFIED);

    // Filter validation checks.
    for bad in [
        format!("/map/cells?area={cell_dead}"),
        "/map/cells?area=876875203ffffff&carrier=Unknown".into(),
        "/map/cells?area=876875203ffffff&band=9".into(),
        "/map/cells?area=876875203ffffff&context=subway".into(),
        "/map/cells?area=876875203ffffff&metric=ping".into(),
        "/map/cells?area=876875203ffffff&week=2026-12-15".into(),
        "/map/cells?area=876875203ffffff&unknown=1".into(),
    ] {
        let (st_bad, _, _, _) = get_public(&app, &bad, None).await;
        assert_eq!(st_bad, StatusCode::BAD_REQUEST, "expected 400 for {bad}");
    }
    let (st_unconfigured, _, _, _) =
        get_public(&app, "/map/cells?area=876875201ffffff", None).await;
    assert_eq!(st_unconfigured, StatusCode::NOT_FOUND);

    // Week1 Globe service query: cell_dead shows 100% failure, cell_sparse stays completely unknown.
    let q_w1_svc = format!("/map/cells?area={area}&week={week1}&carrier=Globe&metric=service");
    let (st, etag_w1_svc, raw_cells, cells_json) = get_public(&app, &q_w1_svc, None).await;
    assert_eq!(st, StatusCode::OK);
    let etag_w1_svc = etag_w1_svc.unwrap();
    assert_eq!(cells_json["unit"], "percent");
    assert_eq!(cells_json["method"], "visible-slices-v1");
    for forbidden in [
        "account_id",
        "installation_id",
        "reading_id",
        "evidence_handle",
        "signature",
        "sampling_gaps",
    ] {
        assert!(!raw_cells.contains(forbidden));
    }

    let cells = cells_json["cells"].as_array().unwrap();
    assert_eq!(cells.len(), 2);
    let dead = cells.iter().find(|c| c["cell"] == cell_dead).unwrap();
    let sparse = cells.iter().find(|c| c["cell"] == cell_sparse).unwrap();
    assert_eq!(dead["unknown"], false);
    assert_eq!(dead["selected"]["value"], 100.0);
    assert_eq!(dead["selected"]["count"], 5);
    assert_eq!(dead["selected"]["status"], "observed_dead_zone");
    assert_eq!(sparse["unknown"], true);
    assert_eq!(sparse["selected"]["value"], Value::Null);
    assert_eq!(sparse["selected"]["count"], Value::Null);
    assert_eq!(sparse["selected"]["evidence"], "insufficient_data");

    // Conditional request with matching ETag returns 304.
    let (st_304, _, _, _) = get_public(&app, &q_w1_svc, Some(&etag_w1_svc)).await;
    assert_eq!(st_304, StatusCode::NOT_MODIFIED);

    // ETag changes across filters (metric, carrier, band, context) and across releases.
    let q_w1_dl = format!("/map/cells?area={area}&week={week1}&carrier=Globe&metric=download");
    let (_, etag_w1_dl, _, dl_json) = get_public(&app, &q_w1_dl, None).await;
    assert_eq!(dl_json["unit"], "Mbps");
    assert_ne!(etag_w1_dl.as_deref(), Some(etag_w1_svc.as_str()));

    let q_w1_smart = format!("/map/cells?area={area}&week={week1}&carrier=Smart&metric=service");
    let (_, etag_w1_smart, _, _) = get_public(&app, &q_w1_smart, None).await;
    assert_ne!(etag_w1_smart.as_deref(), Some(etag_w1_svc.as_str()));

    let q_w1_band = format!("/map/cells?area={area}&week={week1}&carrier=Globe&band=0");
    let (_, etag_w1_band, _, _) = get_public(&app, &q_w1_band, None).await;
    assert_ne!(etag_w1_band.as_deref(), Some(etag_w1_svc.as_str()));

    let q_w1_ctx = format!("/map/cells?area={area}&week={week1}&carrier=Globe&context=indoor");
    let (_, etag_w1_ctx, _, ctx_json) = get_public(&app, &q_w1_ctx, None).await;
    assert_ne!(etag_w1_ctx.as_deref(), Some(etag_w1_svc.as_str()));
    assert!(
        ctx_json["cells"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["unknown"] == true)
    );

    let q_w2_svc = format!("/map/cells?area={area}&week={week2}&carrier=Globe&metric=service");
    let (_, etag_w2_svc, _, _) = get_public(&app, &q_w2_svc, None).await;
    assert_ne!(etag_w2_svc.as_deref(), Some(etag_w1_svc.as_str()));

    // Quarantine week1 -> map refuses week1 and drops it from areas release list.
    {
        let mut tx = db.begin().await.unwrap();
        quarantine(&mut tx, week1).await.unwrap();
        tx.commit().await.unwrap();
    }
    let (st_q, _, _, _) = get_public(&app, &q_w1_svc, None).await;
    assert_eq!(st_q, StatusCode::NOT_FOUND);
    let (_, areas_etag2, _, areas_json2) = get_public(&app, "/map/areas", None).await;
    assert_ne!(areas_etag2.as_deref(), Some(areas_etag.as_str()));
    assert_eq!(areas_json2["releases"].as_array().unwrap().len(), 1);
}
