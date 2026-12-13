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
