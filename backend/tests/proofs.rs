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

async fn isolated() -> (PgPool, PgPool, String) {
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
    (base, db, schema)
}

#[tokio::test]
async fn freezes_once_per_utc_day_and_erases_only_private_material() {
    let (base, db, schema) = isolated().await;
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

use alloy::primitives::{Address, B256, keccak256};
use sagapps::{
    modules::proofs::anchor_next,
    platform::chain::{Deployment, LocalChain},
};

async fn queued(db: &PgPool, d: Deployment, day: i32) -> B256 {
    let id = keccak256(Uuid::new_v4().as_bytes());
    sqlx::query(
        "INSERT INTO proof_batches(batch_id,decision_day,chain_id,registry,root,frozen_at)
 VALUES($1,DATE '2026-01-01'+$2,31337,$3,$4,now())",
    )
    .bind(id.as_slice())
    .bind(day)
    .bind(d.registry.as_slice())
    .bind([9u8; 32].as_slice())
    .execute(db)
    .await
    .unwrap();
    id
}

async fn due(db: &PgPool) {
    sqlx::query("UPDATE proof_batches SET check_after=now()")
        .execute(db)
        .await
        .unwrap();
}

#[tokio::test]
async fn lost_response_reconciles_once_and_mismatch_halts() {
    use axum::{Json, Router, routing::post};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let (base, db, schema) = isolated().await;
    let d = Deployment {
        chain_id: 31337,
        registry: Address::repeat_byte(1),
        publisher: Address::repeat_byte(2),
        code_hash: keccak256([1]),
    };
    let id = queued(&db, d, 0).await;
    let writes = Arc::new(AtomicUsize::new(0));
    let sent = writes.clone();
    let root = B256::repeat_byte(9);
    let hash = B256::repeat_byte(8);
    let tx = B256::repeat_byte(7);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let chain = LocalChain::new(&format!("http://{}", listener.local_addr().unwrap()), d).unwrap();
    let app=Router::new().route("/",post(move |Json(body):Json<Value>| {
 let sent=sent.clone();
 async move {
 let result=match body["method"].as_str().unwrap(){
 "eth_chainId"=>json!("0x7a69"),
 "eth_getCode"=>json!("0x01"),
 "eth_call"=>{
 let input=body["params"][0]["data"].as_str().unwrap();
 if !input.ends_with(&hex::encode(id)){json!(B256::repeat_byte(3))}
 else if sent.load(Ordering::SeqCst)==0{json!(B256::ZERO)}else{json!(root)}
 },
 "eth_sendTransaction"=>{sent.fetch_add(1,Ordering::SeqCst);return Json(json!({"jsonrpc":"2.0","id":body["id"],"error":{"code":-32000,"message":"lost reply"}}))},
 "eth_getLogs"=>json!([{"transactionHash":tx}]),
 "eth_getTransactionReceipt"=>json!({"transactionHash":tx,"blockNumber":"0x2","status":"0x1","blockHash":hash,"logs":[{
 "address":d.registry,"topics":[keccak256("BatchAnchored(bytes32,bytes32)"),id],"data":root
 }]}),
 "eth_getBlockByNumber"=>json!({"hash":hash,"number":"0x2"}),
 _=>panic!("unexpected RPC method")
 };
 Json(json!({"jsonrpc":"2.0","id":body["id"],"result":result}))
 }}));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    assert!(anchor_next(&db, &chain).await.unwrap());
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM proof_batches WHERE state='delayed'"
        )
        .await,
        1
    );
    queued(&db, d, 1).await;
    due(&db).await;
    for _ in 0..2 {
        assert!(anchor_next(&db, &chain).await.unwrap());
    }
    assert_eq!(count(&db,"SELECT count(*) FROM proof_batches WHERE state='confirmed' AND finality_method='finalized'").await,1);
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM proof_batches WHERE state='halted'"
        )
        .await,
        1
    );
    due(&db).await;
    anchor_next(&db, &chain).await.unwrap();
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM outbox_events WHERE topic='BatchConfirmed'"
        )
        .await,
        1
    );
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    sqlx::query("UPDATE proof_batches SET block_hash=$1 WHERE state='confirmed'")
        .bind([55u8; 32].as_slice())
        .execute(&db)
        .await
        .unwrap();
    due(&db).await;
    anchor_next(&db, &chain).await.unwrap();
    assert_eq!(
        count(&db, "SELECT count(*) FROM proof_batches WHERE pause_writes").await,
        1
    );
    queued(&db, d, 2).await;
    assert!(!anchor_next(&db, &chain).await.unwrap());
    server.abort();
    db.close().await;
    sqlx::query(&format!("DROP SCHEMA {schema} CASCADE"))
        .execute(&base)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires a disposable Anvil registry and local test database"]
async fn anvil_anchor() {
    let (base, db, schema) = isolated().await;
    let path = std::env::var("TEST_ANVIL_MANIFEST")
        .unwrap_or_else(|_| "../contracts/deployments/registry.json".into());
    let url = std::env::var("TEST_ANVIL_URL").unwrap();
    let chain = LocalChain::from_manifest(&url, &std::fs::read(path).unwrap()).unwrap();
    queued(&db, chain.deployment, 0).await;
    anchor_next(&db, &chain).await.unwrap();
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM proof_batches WHERE state='submitted'"
        )
        .await,
        1
    );
    let rpc = alloy::rpc::client::RpcClient::new_http(url.parse().unwrap());
    // Anvil exposes finalized and may lag more than twelve blocks.
    for _ in 0..12 {
        let _: Value = rpc.request("anvil_mine", json!(["0xc"])).await.unwrap();
        due(&db).await;
        anchor_next(&db, &chain).await.unwrap();
        if count(
            &db,
            "SELECT count(*) FROM proof_batches WHERE state='confirmed'",
        )
        .await
            == 1
        {
            break;
        }
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM proof_batches WHERE state='submitted'"
            )
            .await,
            1
        );
    }
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM proof_batches WHERE state='confirmed'"
        )
        .await,
        1
    );
    db.close().await;
    sqlx::query(&format!("DROP SCHEMA {schema} CASCADE"))
        .execute(&base)
        .await
        .unwrap();
}

async fn owner(db: &PgPool) -> (Uuid, String) {
    use sha3::{Digest, Sha3_256};
    let id = Uuid::new_v4();
    let token = Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO accounts VALUES($1,$2,'fixture',now())")
        .bind(id)
        .bind(format!("{id}@example.test"))
        .execute(db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions(id,account_id,family_id,authenticated_at,access_hash,refresh_hash)
         VALUES ($1,$2,$3,now(),$4,$5)",
    )
    .bind(Uuid::new_v4())
    .bind(id)
    .bind(Uuid::new_v4())
    .bind(Sha3_256::digest(token.as_bytes()).as_slice())
    .bind(Sha3_256::digest(Uuid::new_v4().as_bytes()).as_slice())
    .execute(db)
    .await
    .unwrap();
    (id, token)
}

async fn get(db: &PgPool, path: &str, token: &str, status: u16) -> Value {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;
    let mut req = Request::get(path);
    if !token.is_empty() {
        req = req.header("Authorization", format!("Bearer {token}"));
    }
    let res = sagapps::application(db.clone())
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), status);
    if status == 200 && path.contains("/me/") {
        assert_eq!(res.headers()["cache-control"], "private, no-store");
    }
    serde_json::from_slice(&to_bytes(res.into_body(), 65536).await.unwrap()).unwrap()
}

#[tokio::test]
async fn receipt_export_requires_owner_and_unexpired_material() {
    let (base, db, schema) = isolated().await;
    let (account, token) = owner(&db).await;
    let (_, other) = owner(&db).await;
    let phone = Uuid::new_v4();
    sqlx::query("INSERT INTO installations VALUES($1,$2,$3)")
        .bind(phone)
        .bind(account)
        .bind(vec![2u8; 33])
        .execute(&db)
        .await
        .unwrap();
    let now = Utc::now();
    let then = now - Duration::days(2);
    let id = add_fact(&db, account, phone, then, then).await;
    let path = format!("/v1/me/receipts/{id}");
    get(&db, &path, "", 401).await;
    get(&db, &path, &other, 404).await;
    assert_eq!(
        get(&db, &path, &token, 200).await,
        json!({"status":"waiting"})
    );
    let batch = freeze_due(&db, now, [7; 20]).await.unwrap()[0];
    let public = format!("/v1/batches/0x{}", hex::encode(batch));
    sqlx::query("UPDATE proof_batches SET state='delayed'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        get(&db, &path, &token, 200).await,
        json!({"status":"delayed"})
    );
    sqlx::query("UPDATE proof_batches SET state='confirmed',transaction_hash=$1,block_hash=$2,block_number=42,finality_method='finalized'")
 .bind([3u8;32].as_slice()).bind([4u8;32].as_slice()).execute(&db).await.unwrap();
    get(&db, &path, &other, 404).await;
    let receipt = get(&db, &path, &token, 200).await;
    assert_eq!(receipt["payload"]["reading_id"], json!(id));
    assert_eq!(receipt["siblings"], json!([]));
    assert_eq!(receipt["block_number"], 42);
    assert_eq!(receipt["status"], "confirmed");
    let exposed = get(&db, &public, "", 200).await;
    assert_eq!(
        exposed,
        json!({"chain_id":31337,"status":"confirmed","root":receipt["root"],"transaction_hash":receipt["transaction_hash"]})
    );
    for key in ["account_id", "evidence_handle", "installation_id"] {
        assert!(receipt.get(key).is_none());
    }
    let handle: Uuid = sqlx::query_scalar("SELECT evidence_handle FROM proof_references")
        .fetch_one(&db)
        .await
        .unwrap();
    sqlx::query("UPDATE batch_members SET expires_at=now()")
        .execute(&db)
        .await
        .unwrap();
    get(&db, &path, &token, 404).await;
    sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(account)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(get(&db, &public, "", 200).await, exposed);
    assert_eq!(
        sagapps::modules::proofs::confirmed_batch(&db, handle)
            .await
            .unwrap()
            .unwrap()
            .batch_id,
        batch
    );
    db.close().await;
    sqlx::query(&format!("DROP SCHEMA {schema} CASCADE"))
        .execute(&base)
        .await
        .unwrap();
}
