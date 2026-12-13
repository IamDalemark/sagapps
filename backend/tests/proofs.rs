use sagapps::modules::proofs::{Commitment, MerkleTree, verify};
use serde_json::Value;

fn bytes<const N: usize>(value: &Value) -> [u8; N] {
    hex::decode(value.as_str().unwrap().strip_prefix("0x").unwrap())
        .unwrap()
        .try_into()
        .unwrap()
}

#[test]
fn shared_receipts_match_every_branch_and_reject_mutations() {
    let data: Value = serde_json::from_str(include_str!("../../fixtures/receipts.json")).unwrap();
    let mut leaves = vec![];
    for row in data["readings"].as_array().unwrap() {
        let input = Commitment {
            chain_id: data["chainId"].as_u64().unwrap(),
            registry: bytes(&data["registry"]),
            batch: bytes(&data["batch"]),
            owner: bytes(&row["owner"]),
            observation: sagapps::modules::proofs::digest(&row["payload"]).unwrap(),
            policy: sagapps::modules::proofs::digest(&data["policy"]).unwrap(),
            mask: row["mask"].as_u64().unwrap() as u8,
            salt: bytes(&row["salt"]),
        };
        assert_eq!(input.observation, bytes(&row["observation"]));
        assert_eq!(input.policy, bytes(&data["policyDigest"]));
        assert_eq!(input.encode().unwrap(), bytes::<288>(&row["encoded"]));
        let leaf = input.leaf().unwrap();
        assert_eq!(leaf, bytes(&row["leaf"]));
        leaves.push(leaf);
        let mut changed = row["payload"].clone();
        changed["download_kbps"] = 42.into();
        let mut bad = input;
        bad.observation = sagapps::modules::proofs::digest(&changed).unwrap();
        assert_ne!(bad.leaf().unwrap(), leaf);
        for change in 0..7 {
            let mut bad = input;
            match change {
                0 => bad.chain_id += 1,
                1 => bad.registry[0] ^= 1,
                2 => bad.owner[0] ^= 1,
                3 => bad.salt[0] ^= 1,
                4 => bad.policy[0] ^= 1,
                5 => bad.mask ^= 1,
                _ => bad.batch[0] ^= 1,
            }
            assert_ne!(bad.leaf().unwrap(), leaf);
        }
        bad.mask = 32;
        assert!(bad.leaf().is_err());
    }
    assert!(MerkleTree::new(&[]).is_none());
    for n in [1, 2, 3, 5] {
        let case = &data[format!("tree{n}")];
        let tree = MerkleTree::new(&leaves[..n]).unwrap();
        let root = bytes(&case["root"]);
        assert_eq!(tree.root(), root);
        let mut reversed = leaves[..n].to_vec();
        reversed.reverse();
        assert_eq!(MerkleTree::new(&reversed).unwrap().root(), root);
        for (index, &leaf) in leaves[..n].iter().enumerate() {
            let mut proof: Vec<[u8; 32]> = case["proofs"][index]
                .as_array()
                .unwrap()
                .iter()
                .map(bytes)
                .collect();
            assert_eq!(tree.proof(index).unwrap(), proof);
            assert!(verify(leaf, &proof, root));
            if !proof.is_empty() {
                proof[0][0] ^= 1;
                assert!(!verify(leaf, &proof, root));
            }
        }
        assert!(tree.proof(n).is_none());
    }
}

mod support;
use chrono::{DateTime, Duration, Utc};
use sagapps::modules::proofs::{digest, freeze_due, maintain_receipts};
use serde_json::json;
use sqlx::{PgPool, Row};
use uuid::Uuid;

async fn add_fact(
    db: &PgPool,
    account: Uuid,
    installation: Uuid,
    captured: DateTime<Utc>,
    decided: DateTime<Utc>,
) -> Uuid {
    let id = Uuid::new_v4();
    let payload = json!({"reading_id":id,"consent_revision":1,"outcome":"no_service"});
    let hash = format!("0x{}", hex::encode(digest(&payload).unwrap()));
    sqlx::query("INSERT INTO readings(id,account_id,installation_id,captured_at,cell,area,carrier,context,band,outcome,digest,payload,signature)
        VALUES($1,$2,$3,$4,'886875202bfffff','876875202ffffff','Globe','unknown',0,'no_service',$5,$6,'fixture')")
        .bind(id).bind(account).bind(installation).bind(captured).bind(&hash).bind(payload).execute(db).await.unwrap();
    sqlx::query("INSERT INTO decisions VALUES($1,'verified','matched',$2,1,$3)")
        .bind(id)
        .bind(captured + Duration::hours(72))
        .bind(decided)
        .execute(db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO verified_facts(reading_id,evidence_handle,account_id,digest,captured_at,decided_at,area,week,cell,carrier,band,context,consent_revision,policy_version,field_mask,service_available)
        SELECT id,$1,account_id,digest,captured_at,$2,area,$3,cell,carrier,band,context,1,'pilot-v1',1,false FROM readings WHERE id=$4")
        .bind(Uuid::new_v4()).bind(decided).bind(captured.date_naive()).bind(id).execute(db).await.unwrap();
    id
}

async fn count(db: &PgPool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(db).await.unwrap()
}

#[tokio::test]
async fn freezes_once_per_utc_day_and_erases_only_private_material() {
    let base = support::database().await;
    // Isolate the entire pilot, including other tests' historical verified readings.
    let schema = format!("proofs_{}", Uuid::new_v4().simple());
    sqlx::query(&format!("CREATE SCHEMA {schema}"))
        .execute(&base)
        .await
        .unwrap();
    let options = base
        .connect_options()
        .as_ref()
        .clone()
        .options([("search_path", schema.as_str())]);
    let db = PgPool::connect_with(options).await.unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    let now: DateTime<Utc> = "2026-12-10T00:00:00Z".parse().unwrap();
    let account = Uuid::new_v4();
    let installation = Uuid::new_v4();
    let registry = [7; 20];
    sqlx::query("INSERT INTO accounts VALUES($1,'proof@example.test','fixture',now())")
        .bind(account)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO installations VALUES($1,$2,$3)")
        .bind(installation)
        .bind(account)
        .bind(vec![1u8; 33])
        .execute(&db)
        .await
        .unwrap();
    assert!(freeze_due(&db, now, registry).await.unwrap().is_empty());
    let old = now - Duration::days(29);
    let first = add_fact(&db, account, installation, old, now - Duration::days(28)).await;
    add_fact(
        &db,
        account,
        installation,
        old,
        now - Duration::days(28) + Duration::seconds(1),
    )
    .await;
    add_fact(&db, account, installation, now - Duration::hours(1), now).await;
    add_fact(&db, account, installation, old - Duration::days(1), old).await;
    assert_eq!(maintain_receipts(&db, now).await.unwrap(), 2);
    assert!(freeze_due(&db, now, [0; 20]).await.is_err());
    assert_eq!(count(&db, "SELECT count(*) FROM proof_batches").await, 0);
    sqlx::query("UPDATE verified_facts SET policy_version='unknown' WHERE reading_id=$1")
        .bind(first)
        .execute(&db)
        .await
        .unwrap();
    assert!(freeze_due(&db, now, registry).await.is_err());
    sqlx::query("UPDATE verified_facts SET policy_version='pilot-v1' WHERE reading_id=$1")
        .bind(first)
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE readings SET payload=payload || jsonb_build_object('changed',true) WHERE id=$1",
    )
    .bind(first)
    .execute(&db)
    .await
    .unwrap();
    assert!(freeze_due(&db, now, registry).await.is_err());
    assert_eq!(count(&db, "SELECT count(*) FROM proof_references").await, 0);
    sqlx::query("UPDATE readings SET payload=payload-'changed' WHERE id=$1")
        .bind(first)
        .execute(&db)
        .await
        .unwrap();
    let (a, b) = tokio::join!(
        freeze_due(&db, now, registry),
        freeze_due(&db, now, registry)
    );
    assert_eq!(a.unwrap().len() + b.unwrap().len(), 1);
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM proof_batches WHERE decision_day='2026-11-12'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM outbox_events WHERE topic='BatchFrozen'"
        )
        .await,
        1
    );
    assert_eq!(
        count(&db, "SELECT count(DISTINCT owner_ref) FROM batch_members").await,
        2
    );
    assert_eq!(
        count(&db, "SELECT count(DISTINCT salt) FROM batch_members").await,
        2
    );
    assert_eq!(maintain_receipts(&db, now).await.unwrap(), 0);
    let row = sqlx::query(
        "SELECT * FROM batch_members JOIN proof_batches USING(batch_id) WHERE reading_id=$1",
    )
    .bind(first)
    .fetch_one(&db)
    .await
    .unwrap();
    let word = |key: &str| row.get::<Vec<u8>, _>(key).try_into().unwrap();
    let input = Commitment {
        chain_id: 31337,
        registry,
        batch: word("batch_id"),
        owner: word("owner_ref"),
        observation: digest(&row.get::<Value, _>("payload")).unwrap(),
        policy: digest(&row.get::<Value, _>("policy")).unwrap(),
        mask: 1,
        salt: word("salt"),
    };
    let siblings: Vec<[u8; 32]> = row
        .get::<Vec<Vec<u8>>, _>("siblings")
        .into_iter()
        .map(|s| s.try_into().unwrap())
        .collect();
    assert!(verify(input.leaf().unwrap(), &siblings, word("root")));
    let tomorrow = now + Duration::days(1);
    assert_eq!(maintain_receipts(&db, tomorrow).await.unwrap(), 0);
    assert_eq!(count(&db, "SELECT count(*) FROM batch_members").await, 0);
    assert_eq!(freeze_due(&db, tomorrow, registry).await.unwrap().len(), 1);
    sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(account)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(count(&db, "SELECT count(*) FROM batch_members").await, 0);
    assert_eq!(count(&db, "SELECT count(*) FROM proof_references").await, 3);
    assert_eq!(count(&db, "SELECT count(*) FROM proof_batches").await, 2);
    db.close().await;
    sqlx::query(&format!("DROP SCHEMA {schema} CASCADE"))
        .execute(&base)
        .await
        .unwrap();
}
