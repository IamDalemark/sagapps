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
