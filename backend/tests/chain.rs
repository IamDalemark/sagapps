use alloy::primitives::{Address, B256, keccak256};
use sagapps::platform::chain::{Deployment, Finality, Receipt, Status, assess};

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
