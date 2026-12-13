import { loadMember } from "../identity/collection";
import { pending, queuedScope, resolvePending, type PendingReading } from "./queue";
import { startReadingSync, syncBatch } from "./sync";

jest.mock("../../../modules/radio", () => ({ requestId: () => "unique-request" }));
jest.mock("../identity/collection", () => ({ bindCollection: () => () => {}, loadMember: jest.fn() }));
jest.mock("./queue", () => ({ pending: jest.fn(), queuedScope: jest.fn(), resolvePending: jest.fn() }));

const scope = { origin: "https://pilot.example", account: "member" };
const member = { id: scope.account, enrolled: true, consent: { revision: 2, manual: true, background: false, probes: false } };
const reading = (id: string, revision = 2) => ({
  envelope: { payload: { reading_id: id, consent_revision: revision }, signature: "original-" + id },
  digest: "digest-" + id,
}) as PendingReading;
const ordered = [reading("first"), reading("second"), reading("third")];
const result = (status: string, reading_id: string) => ({ status, reading_id });
const response = (items: object[]) => new Response(JSON.stringify({ items }));
const options = () => ({
  scope, accessToken: async () => "token", signal: new AbortController().signal,
});

beforeEach(() => {
  jest.mocked(loadMember).mockResolvedValue(member);
  jest.mocked(pending).mockResolvedValue(ordered);
});

it("resends unmodified items after a lost response and applies each returned disposition", async () => {
  const send = jest.spyOn(global, "fetch").mockRejectedValueOnce(new TypeError("connection lost"))
    .mockResolvedValueOnce(response([
      result("accepted", "first"), result("rejected", "second"), result("conflict", "third"),
    ]));
  expect(await syncBatch(options())).toBe("retry");
  expect(resolvePending).not.toHaveBeenCalled();
  expect(await syncBatch(options())).toBe("progress");
  expect(send.mock.calls).toHaveLength(2);
  for (const [url, init] of send.mock.calls) {
    expect(url).toBe(scope.origin + "/v1/readings");
    expect(init?.headers).toMatchObject({ Authorization: "Bearer token", "Idempotency-Key": "unique-request" });
    expect(JSON.parse(String(init?.body))).toEqual({ items: ordered.map(item => item.envelope) });
  }
  expect(resolvePending).toHaveBeenCalledWith(scope, [
    { id: "first", status: "accepted" }, { id: "second", status: "rejected" }, { id: "third", status: "conflict" },
  ]);
});

it("keeps an unacknowledged item while applying valid siblings", async () => {
  jest.spyOn(global, "fetch").mockResolvedValue(response([
    result("accepted", "first"), result("unexpected", "second"), result("accepted", "third"),
  ]));
  expect(await syncBatch(options())).toBe("retry");
  expect(resolvePending).toHaveBeenCalledWith(scope, [
    { id: "first", status: "accepted" }, { id: "third", status: "accepted" },
  ]);
});

it("sends only the oldest twenty and drops items from revoked consent revisions", async () => {
  const send = jest.spyOn(global, "fetch").mockResolvedValue(response([]));
  const recent = [...Array(22)].map((_, index) => reading(String(index)));
  jest.mocked(pending).mockResolvedValue([reading("revoked", 1), ...recent]);
  expect(await syncBatch(options())).toBe("retry");
  expect(loadMember).toHaveBeenCalledWith("token", scope.account);
  expect(resolvePending).toHaveBeenCalledWith(scope, [{ id: "revoked", status: "rejected" }]);
  expect(JSON.parse(String(send.mock.calls[0]?.[1]?.body))).toEqual({
    items: recent.slice(0, 20).map(item => item.envelope),
  });
});

it("holds work when consent cannot be confirmed and discards it when consent was revoked", async () => {
  const send = jest.spyOn(global, "fetch");
  jest.mocked(loadMember).mockRejectedValueOnce(new TypeError("offline"))
    .mockResolvedValueOnce({ ...member, consent: { ...member.consent, manual: false } });
  expect(await syncBatch(options())).toBe("retry");
  expect(resolvePending).not.toHaveBeenCalled();
  expect(await syncBatch(options())).toBe("progress");
  expect(resolvePending).toHaveBeenCalledWith(scope, ordered.map(({ envelope }) => ({
    id: envelope.payload.reading_id, status: "rejected",
  })));
  expect(send).not.toHaveBeenCalled();
});

it("stops before upload when withdrawal interrupts a consent check", async () => {
  const send = jest.spyOn(global, "fetch");
  const controller = new AbortController();
  jest.mocked(loadMember).mockImplementationOnce(async () => {
    controller.abort();
    return member;
  });
  await syncBatch({ ...options(), signal: controller.signal });
  expect(send).not.toHaveBeenCalled();
  expect(resolvePending).not.toHaveBeenCalled();
});

it("recovers queued work on reopening and backs off before retrying a lost response", async () => {
  jest.useFakeTimers();
  const original = process.env.EXPO_PUBLIC_API_URL;
  process.env.EXPO_PUBLIC_API_URL = scope.origin;
  jest.mocked(queuedScope).mockResolvedValue(scope);
  jest.mocked(pending).mockResolvedValueOnce([ordered[0]!]).mockResolvedValueOnce([ordered[0]!])
    .mockResolvedValue([]);
  const send = jest.spyOn(global, "fetch").mockRejectedValueOnce(new TypeError("offline"))
    .mockResolvedValueOnce(response([result("accepted", "first")]));
  const stop = startReadingSync(options().accessToken);
  try {
    await jest.advanceTimersByTimeAsync(0);
    expect(send).toHaveBeenCalledTimes(1);
    await jest.advanceTimersByTimeAsync(1_999);
    expect(send).toHaveBeenCalledTimes(1);
    await jest.advanceTimersByTimeAsync(1);
    expect(send).toHaveBeenCalledTimes(2);
    expect(resolvePending).toHaveBeenCalledWith(scope, [{ id: "first", status: "accepted" }]);
  } finally {
    stop();
    jest.useRealTimers();
    if (original === undefined) delete process.env.EXPO_PUBLIC_API_URL;
    else process.env.EXPO_PUBLIC_API_URL = original;
  }
});
