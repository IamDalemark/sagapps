import { keccak_256 } from "@noble/hashes/sha3";
import { bytesToHex, hexToBytes, utf8ToBytes } from "@noble/hashes/utils";
import { apiOrigin } from "../../api";
import { observationDigest } from "../../boundaries";

export type Proof = {
  status: "confirmed"; reading_id: string; chain_id: number; registry: string;
  batch_id: string; root: string; owner_ref: string; salt: string; field_mask: number;
  payload: Record<string, unknown>; policy: Record<string, unknown>; siblings: string[];
  transaction_hash: string; block_hash: string; block_number: number;
  finality_method: "finalized" | "provisional_12";
};

function fixed(value: string, size = 32) {
  if (typeof value !== "string" || value.length !== 2 + size * 2 || !/^0x[\da-f]+$/i.test(value)) {
    throw new Error("Invalid receipt field");
  }
  return value.slice(2).toLowerCase();
}

const hash = (hex: string) => bytesToHex(keccak_256(hexToBytes(hex)));
const signature = (text: string) => bytesToHex(keccak_256(utf8ToBytes(text)));
const uint = (n: number) => n.toString(16).padStart(64, "0");

export function leaf(p: Proof) {
  if (!Number.isSafeInteger(p.chain_id) || p.chain_id < 1 ||
      !Number.isInteger(p.field_mask) || p.field_mask < 1 || p.field_mask > 31) {
    throw new Error("Invalid chain or mask");
  }
  const encoded = [
    signature("SAGAPPS_READING_V1"), uint(p.chain_id), fixed(p.registry, 20).padStart(64, "0"),
    fixed(p.batch_id), fixed(p.owner_ref), fixed(observationDigest(p.payload).keccak256),
    fixed(observationDigest(p.policy).keccak256), uint(p.field_mask), fixed(p.salt),
  ].join("");
  return "0x" + hash(hash(encoded));
}

export function verify(p: Proof, acceptedDigest: string, registryRoot: string) {
  try {
    if (!Array.isArray(p.siblings) || p.siblings.length > 256 ||
        observationDigest(p.payload).keccak256 !== acceptedDigest) return false;
    let node = fixed(leaf(p));
    for (const sibling of p.siblings) {
      const other = fixed(sibling);
      node = hash(node < other ? node + other : other + node);
    }
    return node === fixed(p.root) && node === fixed(registryRoot);
  } catch {
    return false;
  }
}

type ChainLog = { address: string; topics: string[]; data: string; removed?: boolean };
type Transaction = {
  transactionHash: string; blockHash: string; blockNumber: string; status: string; logs: ChainLog[];
};
type Block = { number: string; hash: string };

function height(value: string) {
  if (!/^0x[\da-f]+$/i.test(value) || !Number.isSafeInteger(Number(value))) throw new Error("Invalid block");
  return Number(value);
}

class UnsupportedFinality extends Error {}

// The RPC and deployment are pinned by the build, never supplied by the receipt API.
export async function checkChain(p: Proof, readingId: string, digest: string, signal: AbortSignal) {
  const url = apiOrigin(process.env.EXPO_PUBLIC_PROOF_RPC_URL ?? "") ?? "";
  const address = process.env.EXPO_PUBLIC_REGISTRY_ADDRESS;
  const codeHash = process.env.EXPO_PUBLIC_REGISTRY_CODE_HASH;
  if (!url || !address || !codeHash) return "unconfigured";
  if (p.status !== "confirmed" || p.reading_id !== readingId || p.payload.reading_id !== readingId ||
      p.chain_id !== 31337 || fixed(p.registry, 20) !== fixed(address, 20) ||
      !Number.isSafeInteger(p.block_number) || p.block_number < 0 || !verify(p, digest, p.root)) return "invalid";
  let sequence = 0;
  async function rpc<T>(method: string, params: unknown[]): Promise<T> {
    const id = ++sequence;
    const response = await fetch(url, {
      method: "POST", redirect: "error", credentials: "omit", signal,
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id, method, params }),
    });
    if (!response.ok) throw new Error("Chain unavailable");
    const body = await response.json();
    if (body?.id === id && body.jsonrpc === "2.0" && method === "eth_getBlockByNumber" &&
        params[0] === "finalized" && body.error?.code === -32602 && /finalized/i.test(body.error.message)) {
      throw new UnsupportedFinality();
    }
    if (body?.id !== id || body.jsonrpc !== "2.0" || body.error || body.result == null) {
      throw new Error("Invalid chain response");
    }
    return body.result;
  }
  const batch = "0x" + fixed(p.batch_id);
  const tx = "0x" + fixed(p.transaction_hash);
  const block = "0x" + p.block_number.toString(16);
  const [chain, code, receipt, canonical] = await Promise.all([
    rpc<string>("eth_chainId", []), rpc<string>("eth_getCode", [address, "latest"]),
    rpc<Transaction>("eth_getTransactionReceipt", [tx]),
    rpc<Block>("eth_getBlockByNumber", [block, false]),
  ]);
  if (height(chain) !== p.chain_id || !/^0x[\da-f]+$/i.test(code) || hash(code.slice(2)) !== fixed(codeHash) ||
      receipt.status !== "0x1" || receipt.transactionHash !== tx || receipt.blockHash !== p.block_hash ||
      canonical.hash !== p.block_hash || height(canonical.number) !== p.block_number ||
      height(receipt.blockNumber) !== p.block_number || !receipt.logs.some(log =>
        !log.removed && fixed(log.address, 20) === fixed(address, 20) && log.topics.length === 2 &&
        log.topics[0] === "0x" + signature("BatchAnchored(bytes32,bytes32)") &&
        log.topics[1] === batch && log.data === p.root)) return "invalid";
  if (!["finalized", "provisional_12"].includes(p.finality_method)) return "invalid";
  try {
    const finalized = await rpc<Block>("eth_getBlockByNumber", ["finalized", false]);
    if (height(finalized.number) < p.block_number) return "pending";
  } catch (error) {
    if (!(error instanceof UnsupportedFinality) || p.finality_method !== "provisional_12") throw error;
    if (height(await rpc<string>("eth_blockNumber", [])) < p.block_number + 12) return "pending";
  }
  const data = "0x" + signature("rootOf(bytes32)").slice(0, 8) + fixed(batch);
  const root = await rpc<string>("eth_call", [{ to: address, data }, block]);
  return verify(p, digest, root) ? "verified" : "invalid";
}
