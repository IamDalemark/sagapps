import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { Alert, Share } from "react-native";
import vectors from "../../../../fixtures/receipts.json";
import { observationDigest } from "../../boundaries";
import { Receipt } from "./Receipt";
import { leaf, verify, type Proof } from "./verify";

const reading = vectors.readings[0]!;
const word = (byte: string) => "0x" + byte.repeat(32);
const base: Proof = {
  status: "confirmed", chain_id: vectors.chainId, registry: vectors.registry, batch_id: vectors.batch,
  policy: vectors.policy, payload: reading.payload, owner_ref: reading.owner, salt: reading.salt,
  field_mask: reading.mask, siblings: vectors.tree2.proofs[0]!, root: vectors.tree2.root,
  block_number: 3, transaction_hash: word("aa"), block_hash: word("bb"), finality_method: "finalized",
  reading_id: "fixture",
};

it.each([vectors.tree1, vectors.tree2, vectors.tree3, vectors.tree5])("matches every shared receipt in $root", tree => {
  tree.proofs.forEach((siblings, i) => {
    const r = vectors.readings[i]!;
    const p = { ...base, owner_ref: r.owner, salt: r.salt, field_mask: r.mask, payload: r.payload, siblings, root: tree.root };
    expect(leaf(p)).toBe(r.leaf);
    expect(verify(p, r.observation, tree.root)).toBe(true);
  });
});

it("rejects changed commitments and malformed proofs", () => {
  for (const edit of [
    { payload: { ...reading.payload, download_kbps: 2001 } }, { owner_ref: word("01") },
    { salt: word("55") }, { chain_id: 1 }, { registry: "0x" + "11".repeat(20) },
    { siblings: [word("ff")] }, { field_mask: 32 }, { field_mask: 0 }, { batch_id: "0x1" },
    { policy: { ...vectors.policy, minimum: 1 } }, { root: word("00") },
  ]) expect(verify({ ...base, ...edit }, reading.observation, base.root)).toBe(false);
  expect(verify(base, reading.observation, word("ff"))).toBe(false);
  expect(verify(base, word("55"), base.root)).toBe(false);
});

const payload = { ...reading.payload, reading_id: base.reading_id, cell: "private-cell" };
const proof = { ...base, payload, siblings: [], root: leaf({ ...base, payload }) };
const props = { origin: "https://pilot.example", readingId: base.reading_id,
  digest: observationDigest(payload).keccak256, accessToken: async () => "private-token" };
const rpc = "https://registry.example";
beforeEach(() => {
  process.env.EXPO_PUBLIC_PROOF_RPC_URL = rpc;
  process.env.EXPO_PUBLIC_REGISTRY_ADDRESS = base.registry;
  process.env.EXPO_PUBLIC_REGISTRY_CODE_HASH = "0x5fe7f977e71dba2ea1a68e21057beebb9be2ac30c6410aa38d4f3fbe41dcffd2";
});
afterEach(() => {
  delete process.env.EXPO_PUBLIC_PROOF_RPC_URL;
  delete process.env.EXPO_PUBLIC_REGISTRY_ADDRESS;
  delete process.env.EXPO_PUBLIC_REGISTRY_CODE_HASH;
});

function mockNetwork(root = proof.root, mode = "finalized", head = 15) {
  return jest.spyOn(global, "fetch").mockImplementation(async (url, options) => {
    if (url !== rpc) return new Response(JSON.stringify({ ...proof, finality_method: mode }));
    const { method, id, params } = JSON.parse(String(options?.body));
    if (params[0] === "finalized" && mode === "provisional_12") {
      return new Response(JSON.stringify({ jsonrpc: "2.0", id, error: { code: -32602, message: "unsupported finalized tag" } }));
    }
    const results: Record<string, unknown> = {
      eth_blockNumber: "0x" + head.toString(16), eth_chainId: "0x7a69", eth_getCode: "0x01", eth_call: root,
      eth_getBlockByNumber: { hash: proof.block_hash, number: "0x3" },
      eth_getTransactionReceipt: { blockHash: proof.block_hash, blockNumber: "0x3", transactionHash: proof.transaction_hash,
        status: "0x1", logs: [{ address: proof.registry, topics: [
          "0x4c0e608a4d50e50126a62c87058891a8f2d953fe7d58a748474f5a3d626c68c0", proof.batch_id], data: root }] },
    };
    return new Response(JSON.stringify({ jsonrpc: "2.0", id, result: results[method] }));
  });
}

it("checks independently without disclosing private fields and warns before sharing", async () => {
  const send = mockNetwork();
  const alert = jest.spyOn(Alert, "alert").mockImplementation(() => {});
  const share = jest.spyOn(Share, "share").mockResolvedValue({ action: Share.sharedAction });
  render(<Receipt {...props} />);
  expect(send).not.toHaveBeenCalled();
  fireEvent.press(screen.getByText("Check receipt"));
  expect(await screen.findByText("Receipt verified")).toBeVisible();
  const calls = send.mock.calls.filter(([url]) => url === rpc);
  expect(calls.length).toBeGreaterThanOrEqual(5);
  for (const call of calls) {
    for (const secret of [proof.salt, proof.owner_ref, "private-cell", "private-token"]) {
      expect(JSON.stringify(call)).not.toContain(secret);
    }
  }
  fireEvent.press(screen.getByText("Export receipt"));
  expect(share).not.toHaveBeenCalled();
  expect(alert.mock.calls[0]?.[1]).toMatch(/location/);
  alert.mock.calls[0]?.[2]?.[1]?.onPress?.();
  await waitFor(() => expect(share).toHaveBeenCalled());
});

it("refuses an API root that differs from the independent registry", async () => {
  mockNetwork(word("55"));
  render(<Receipt {...props} />);
  fireEvent.press(screen.getByText("Check receipt"));
  expect(await screen.findByText(/could not be verified/i)).toBeVisible();
  expect(screen.queryByText("Export receipt")).toBeNull();
});

it.each(["waiting","submitted","delayed"])("shows %s without a chain call", async status => {
  const send = jest.spyOn(global, "fetch").mockResolvedValue(new Response(JSON.stringify({ status })));
  render(<Receipt {...props} />);
  fireEvent.press(screen.getByText("Check receipt"));
  expect(await screen.findByText(new RegExp(status, "i"))).toBeVisible();
  expect(send).toHaveBeenCalledTimes(1);
});

it.each([14, 15])("requires 12 subsequent blocks for provisional confirmation at head %i", async head => {
  mockNetwork(proof.root, "provisional_12", head);
  render(<Receipt {...props} />);
  fireEvent.press(screen.getByText("Check receipt"));
  expect(await screen.findByText(head === 15 ? /Provisional, 12 blocks/ : /has not confirmed/)).toBeVisible();
});

it("keeps export unavailable without independent configuration", async () => {
  delete process.env.EXPO_PUBLIC_PROOF_RPC_URL;
  const send = mockNetwork();
  render(<Receipt {...props} />);
  fireEvent.press(screen.getByText("Check receipt"));
  expect(await screen.findByText(/unavailable in this build/)).toBeVisible();
  expect(send).toHaveBeenCalledTimes(1);
  expect(screen.queryByText("Export receipt")).toBeNull();
});

it("allows retry after an outage and clears stale proof data", async () => {
  const send = mockNetwork();
  render(<Receipt {...props} />);
  fireEvent.press(screen.getByText("Check receipt"));
  expect(await screen.findByText("Export receipt")).toBeVisible();
  send.mockRejectedValueOnce(new Error("offline"));
  fireEvent.press(screen.getByText("Check again"));
  expect(await screen.findByText(/Couldn’t reach/)).toBeVisible();
  expect(screen.queryByText("Export receipt")).toBeNull();
  send.mockResolvedValueOnce(new Response(null, { status: 404 }));
  fireEvent.press(screen.getByText("Check again"));
  expect(await screen.findByText(/No receipt available/)).toBeVisible();
});
