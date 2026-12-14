use alloy::primitives::{Address, B256, keccak256};
use sagapps::platform::chain::{Deployment, Finality, LocalChain, Receipt, Status, assess};

use serde_json::{Value, json};

#[test]
fn checks_local_chain_and_exact_runtime() {
    let code = b"synthetic bytecode";
    let mut d = Deployment {
        chain_id: 31337,
        registry: Address::repeat_byte(1),
        publisher: Address::repeat_byte(2),
        code_hash: keccak256(code),
    };
    assert!(d.check(31337, code).is_ok());
    for id in [1, 3338, 9990] {
        assert!(d.check(id, code).is_err());
    }
    assert!(d.check(31337, b"other").is_err());
    assert!(d.check(31337, b"").is_err());
    d.chain_id = 1;
    assert!(d.check(1, code).is_err());
}

#[test]
fn canonical_success_event_and_readback_precede_finality() {
    let hash = B256::repeat_byte(1);
    let r = Receipt {
        number: 20,
        hash,
        success: true,
        event: true,
        readback: true,
    };
    let f = Finality::Finalized(20);
    assert_eq!(assess(None, None, f), Status::Pending);
    assert_eq!(assess(Some(r), Some(B256::ZERO), f), Status::Pending);
    assert_eq!(assess(Some(r), None, f), Status::Pending);
    for bad in [
        Receipt {
            success: false,
            ..r
        },
        Receipt { event: false, ..r },
        Receipt {
            readback: false,
            ..r
        },
    ] {
        assert_eq!(assess(Some(bad), Some(hash), f), Status::Conflict);
    }
    for (head, status) in [
        (Finality::Finalized(19), Status::Pending),
        (f, Status::Confirmed),
        (Finality::Depth(31), Status::Pending),
        (Finality::Depth(32), Status::Confirmed),
    ] {
        assert_eq!(assess(Some(r), Some(hash), head), status);
    }
    assert_eq!(f.method(), "finalized");
    assert_eq!(Finality::Depth(32).method(), "provisional_12");
}

fn manifest() -> Value {
    json!({
        "chainId":31337, "registry":Address::repeat_byte(1), "publisher":Address::repeat_byte(2),
        "admin":Address::repeat_byte(3), "guardian":Address::repeat_byte(4),
        "treasury":Address::repeat_byte(5), "relayer":Address::repeat_byte(6),
        "token":Address::repeat_byte(7), "distributor":Address::repeat_byte(8),
        "codeHash":keccak256([1]), "tokenHash":keccak256([7]), "distributorHash":keccak256([8])
    })
}

#[tokio::test]
async fn suite_checks_identity_roles_decimals_and_free_funding() {
    use alloy::primitives::U256;
    use axum::{Json, Router, routing::post};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new().route(
        "/{scenario}",
        post(
            |axum::extract::Path(scenario): axum::extract::Path<String>,
             Json(body): Json<Value>| async move {
                let params = &body["params"];
                let result = match body["method"].as_str().unwrap() {
                    "eth_chainId" => json!("0x7a69"),
                    "eth_getCode" => json!(&params[0].as_str().unwrap()[..4]),
                    "eth_call" => {
                        let data = params[0]["data"].as_str().unwrap();
                        let selector =
                            |name: &str| format!("0x{}", hex::encode(&keccak256(name)[..4]));
                        let word = match data {
                            s if s == selector("decimals()") => {
                                U256::from(if scenario == "decimals" { 18 } else { 6 })
                            }
                            s if s == selector("registry()") => {
                                U256::from_be_slice(Address::repeat_byte(1).as_slice())
                            }
                            s if s == selector("token()") => {
                                U256::from_be_slice(Address::repeat_byte(7).as_slice())
                            }
                            s if s.starts_with(&selector("balanceOf(address)")) => U256::from(50),
                            s if s == selector("reserved()") => {
                                U256::from(if scenario == "short" { 51 } else { 15 })
                            }
                            s if s.starts_with(&selector("hasRole(bytes32,address)")) => {
                                U256::from(!s.ends_with("09"))
                            }
                            _ => panic!("unexpected call {data}"),
                        };
                        json!(B256::from(word.to_be_bytes::<32>()))
                    }
                    _ => panic!("unexpected RPC method"),
                };
                Json(json!({"jsonrpc":"2.0","id":body["id"],"result":result}))
            },
        ),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let connect = |d: Value| {
        LocalChain::from_manifest(&format!("{url}/valid"), &serde_json::to_vec(&d).unwrap())
    };
    assert_eq!(
        connect(manifest())
            .unwrap()
            .available_units()
            .await
            .unwrap(),
        35
    );
    for field in [
        "codeHash",
        "tokenHash",
        "distributorHash",
        "guardian",
        "admin",
        "publisher",
        "token",
        "registry",
    ] {
        let mut bad = manifest();
        bad[field] = if field.ends_with("Hash") {
            json!(keccak256([9]))
        } else {
            json!(Address::repeat_byte(9))
        };
        assert!(connect(bad).unwrap().validate().await.is_err(), "{field}");
    }
    let mut bad = manifest();
    bad["relayer"] = bad["admin"].clone();
    assert!(connect(bad).is_err());
    for scenario in ["decimals", "short"] {
        let chain = LocalChain::from_manifest(
            &format!("{url}/{scenario}"),
            &serde_json::to_vec(&manifest()).unwrap(),
        )
        .unwrap();
        assert!(chain.available_units().await.is_err(), "{scenario}");
    }
    server.abort();
}

#[tokio::test]
#[ignore = "requires freshly deployed disposable Anvil suite"]
async fn fresh_anvil_suite() {
    let bytes = std::fs::read("../contracts/deployments/suite.json").unwrap();
    let chain =
        LocalChain::from_manifest(&std::env::var("TEST_ANVIL_URL").unwrap(), &bytes).unwrap();
    assert_eq!(chain.available_units().await.unwrap(), 35_000_000);
}
