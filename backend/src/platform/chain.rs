use alloy::{
    primitives::{Address, B256, Bytes, U64, keccak256},
    rpc::client::RpcClient,
    transports::http::reqwest,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("untrusted deployment or RPC endpoint")]
    Identity,
    #[error("RPC unavailable or malformed response")]
    Rpc,
    #[error("chain evidence does not match the commitment")]
    Conflict,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Deployment {
    pub chain_id: u64,
    pub registry: Address,
    pub publisher: Address,
    pub code_hash: B256,
}

impl Deployment {
    pub fn check(&self, chain_id: u64, code: &[u8]) -> Result<(), Error> {
        if self.chain_id != 31337
            || chain_id != self.chain_id
            || self.registry.is_zero()
            || self.publisher.is_zero()
            || code.is_empty()
            || keccak256(code) != self.code_hash
        {
            return Err(Error::Identity);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Finality {
    Finalized(u64),
    Depth(u64),
}
impl Finality {
    pub fn method(self) -> &'static str {
        match self {
            Self::Finalized(_) => "finalized",
            Self::Depth(_) => "provisional_12",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Receipt {
    pub number: u64,
    pub hash: B256,
    pub success: bool,
    pub event: bool,
    pub readback: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    Pending,
    Confirmed,
    Conflict,
}

pub fn assess(receipt: Option<Receipt>, canonical: Option<B256>, head: Finality) -> Status {
    let Some(r) = receipt else {
        return Status::Pending;
    };
    if canonical != Some(r.hash) {
        return Status::Pending;
    }
    if !r.success || !r.event || !r.readback {
        return Status::Conflict;
    }
    let covered = match head {
        Finality::Finalized(n) => n >= r.number,
        Finality::Depth(n) => n.checked_sub(r.number).is_some_and(|d| d >= 12),
    };
    if covered {
        Status::Confirmed
    } else {
        Status::Pending
    }
}

pub struct LocalChain {
    rpc: RpcClient,
    pub deployment: Deployment,
}

#[derive(Debug, Deserialize)]
struct Block {
    number: U64,
    hash: B256,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Mined {
    transaction_hash: B256,
    block_number: U64,
    block_hash: B256,
    status: U64,
    logs: Vec<Log>,
}

#[derive(Debug, Deserialize)]
struct Log {
    address: Address,
    topics: Vec<B256>,
    data: Bytes,
    removed: Option<bool>,
}

pub struct Observation {
    pub status: Status,
    pub block: B256,
    pub number: u64,
    pub method: &'static str,
}

impl LocalChain {
    pub fn new(url: &str, deployment: Deployment) -> Result<Self, Error> {
        let url = reqwest::Url::parse(url).map_err(|_| Error::Identity)?;
        if url.scheme() != "http"
            || url.host_str() != Some("127.0.0.1")
            || !url.username().is_empty()
            || url.password().is_some()
            || deployment.chain_id != 31337
        {
            return Err(Error::Identity);
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| Error::Rpc)?;
        Ok(Self {
            rpc: RpcClient::new_http_with_client(client, url),
            deployment,
        })
    }

    pub(crate) async fn request<T: serde::de::DeserializeOwned>(
        &self,
        method: &'static str,
        params: Value,
    ) -> Result<T, Error> {
        let value: Value = self
            .rpc
            .request(method, params)
            .await
            .map_err(|_| Error::Rpc)?;
        serde_json::from_value(value).map_err(|_| Error::Rpc)
    }

    pub async fn validate(&self) -> Result<(), Error> {
        let chain: U64 = self.request("eth_chainId", json!([])).await?;
        let code: Bytes = self
            .request("eth_getCode", json!([self.deployment.registry, "latest"]))
            .await?;
        self.deployment.check(chain.to(), &code)
    }

    async fn head(&self) -> Result<Finality, Error> {
        let response = self
            .rpc
            .request::<_, Option<Block>>("eth_getBlockByNumber", json!(["finalized", false]))
            .await;
        match response {
            Ok(Some(block)) => Ok(Finality::Finalized(block.number.to())),
            // An unavailable head or transport outage must never silently weaken finality.
            Err(e)
                if e.as_error_resp().is_some_and(|e| {
                    e.code == -32602 && e.message.to_ascii_lowercase().contains("finalized")
                }) =>
            {
                let height: U64 = self.request("eth_blockNumber", json!([])).await?;
                Ok(Finality::Depth(height.to()))
            }
            _ => Err(Error::Rpc),
        }
    }

    pub async fn observe(
        &self,
        tx: B256,
        topics: &[B256],
        data: &[u8],
        readback: bool,
    ) -> Result<Option<Observation>, Error> {
        self.validate().await?;
        let receipt: Option<Mined> = self
            .request("eth_getTransactionReceipt", json!([tx]))
            .await?;
        let Some(r) = receipt else { return Ok(None) };
        if r.transaction_hash != tx {
            return Err(Error::Rpc);
        }
        let head = self.head().await?;
        let block: Option<Block> = self
            .request("eth_getBlockByNumber", json!([r.block_number, false]))
            .await?;
        let canonical = block.filter(|b| b.number == r.block_number).map(|b| b.hash);
        let event = r.logs.iter().any(|l| {
            l.address == self.deployment.registry
                && l.removed != Some(true)
                && l.topics == topics
                && l.data.as_ref() == data
        });
        let receipt = Receipt {
            number: r.block_number.to(),
            hash: r.block_hash,
            success: r.status == U64::from(1),
            event,
            readback,
        };
        Ok(Some(Observation {
            status: assess(Some(receipt), canonical, head),
            block: receipt.hash,
            number: receipt.number,
            method: head.method(),
        }))
    }
}
