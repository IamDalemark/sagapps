use crate::platform::policy::canonical_json;
use serde_json::Value;
use sha3::{Digest, Keccak256};

pub type Hash = [u8; 32];

fn hash(bytes: impl AsRef<[u8]>) -> Hash {
    Keccak256::digest(bytes).into()
}

pub fn digest(document: &Value) -> serde_json::Result<Hash> {
    Ok(hash(canonical_json(document)?))
}

#[derive(Clone, Copy)]
pub struct Commitment {
    pub chain_id: u64,
    pub registry: [u8; 20],
    pub batch: Hash,
    pub owner: Hash,
    pub observation: Hash,
    pub policy: Hash,
    pub mask: u8,
    pub salt: Hash,
}

#[derive(Debug, thiserror::Error)]
#[error("unsupported eligible field bits")]
pub struct InvalidMask;

impl Commitment {
    pub fn encode(&self) -> Result<[u8; 288], InvalidMask> {
        if self.mask & !0x1f != 0 {
            return Err(InvalidMask);
        }
        // Solidity ABI static words are big-endian with left zero padding.
        let mut words = [[0; 32]; 9];
        words[0] = hash(b"SAGAPPS_READING_V1");
        words[1][24..].copy_from_slice(&self.chain_id.to_be_bytes());
        words[2][12..].copy_from_slice(&self.registry);
        words[3] = self.batch;
        words[4] = self.owner;
        words[5] = self.observation;
        words[6] = self.policy;
        words[7][31] = self.mask;
        words[8] = self.salt;
        Ok(words.as_flattened().try_into().unwrap())
    }

    pub fn leaf(&self) -> Result<Hash, InvalidMask> {
        Ok(hash(hash(self.encode()?)))
    }
}

fn merge(a: Hash, b: Hash) -> Hash {
    hash([a.min(b), a.max(b)].as_flattened())
}

pub fn verify(leaf: Hash, siblings: &[Hash], confirmed_root: Hash) -> bool {
    siblings.iter().copied().fold(leaf, merge) == confirmed_root
}

pub struct MerkleTree {
    levels: Vec<Vec<Hash>>,
    positions: Vec<usize>,
}

impl MerkleTree {
    pub fn new(leaves: &[Hash]) -> Option<Self> {
        if leaves.is_empty() {
            return None;
        }
        let mut order: Vec<_> = (0..leaves.len()).collect();
        order.sort_unstable_by_key(|&i| leaves[i]);
        let mut positions = vec![0; leaves.len()];
        for (rank, &i) in order.iter().enumerate() {
            positions[i] = rank;
        }
        let mut levels = vec![order.into_iter().map(|i| leaves[i]).collect::<Vec<_>>()];
        while levels.last()?.len() > 1 {
            let next = levels
                .last()?
                .chunks(2)
                .map(|pair| match pair {
                    [a, b] => merge(*a, *b),
                    _ => pair[0],
                })
                .collect();
            levels.push(next);
        }
        Some(Self { levels, positions })
    }

    pub fn root(&self) -> Hash {
        self.levels.last().unwrap()[0]
    }

    /// Index into the original input order. Odd promotions have no sibling.
    pub fn proof(&self, index: usize) -> Option<Vec<Hash>> {
        let mut position = *self.positions.get(index)?;
        let mut proof = Vec::new();
        for level in &self.levels {
            if let Some(sibling) = level.get(position ^ 1) {
                proof.push(*sibling);
            }
            position /= 2;
        }
        Some(proof)
    }
}

mod batch;
pub use batch::{BatchError, freeze_due, maintain_receipts};

mod anchor;
pub use anchor::anchor_next;

mod receipts;
pub use receipts::{ConfirmedBatch, confirmed_batch, routes};
