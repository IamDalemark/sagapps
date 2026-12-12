import * as store from "expo-secure-store";
import * as native from "../../../modules/radio";
import { ensureInstallation, signObservation } from "./installation";

jest.mock("expo-secure-store", () => ({ getItemAsync: jest.fn(), setItemAsync: jest.fn() }));
jest.mock("../../../modules/radio", () => ({
  installationPublicKey: jest.fn(), signCanonical: jest.fn(), requestId: jest.fn(() => "request-1"),
}));
const key = "02" + "a".repeat(64);
const id = "00000000-0000-4000-8000-000000000001";
let saved: string | null;
const origin = "https://test.example";
const original = process.env.EXPO_PUBLIC_API_URL;
beforeEach(() => {
  process.env.EXPO_PUBLIC_API_URL = origin;
  saved = null;
  jest.mocked(native.installationPublicKey).mockResolvedValue(key);
  jest.mocked(store.getItemAsync).mockImplementation(async () => saved);
  jest.mocked(store.setItemAsync).mockImplementation(async (_, data) => { saved = data; });
});
afterEach(() => {
  if (original === undefined) delete process.env.EXPO_PUBLIC_API_URL;
  else process.env.EXPO_PUBLIC_API_URL = original;
});

it("registers once, deduplicates concurrent requests, and persists no credentials", async () => {
  const send = jest.spyOn(global, "fetch").mockResolvedValue(new Response(JSON.stringify({ installation_id: id })));
  await Promise.all([ensureInstallation("account", "token"), ensureInstallation("account", "token")]);
  expect(await ensureInstallation("account", "token")).toBe(id);
  expect(send).toHaveBeenCalledTimes(1);
  expect(send).toHaveBeenCalledWith(origin + "/v1/me/installations", expect.objectContaining({
    method: "POST", body: JSON.stringify({ public_key: key }),
    headers: expect.objectContaining({ Authorization: "Bearer token", "Idempotency-Key": "request-1" }),
  }));
  expect(saved).not.toContain("token");
});

it("does not reuse registration after a key changes", async () => {
  const send = jest.spyOn(global, "fetch")
    .mockResolvedValueOnce(new Response(JSON.stringify({ installation_id: id })))
    .mockResolvedValueOnce(new Response(JSON.stringify({ installation_id: "second" })));
  await ensureInstallation("account", "token");
  jest.mocked(native.installationPublicKey).mockResolvedValue("03" + "b".repeat(64));
  expect(await ensureInstallation("account", "token")).toBe("second");
  expect(send).toHaveBeenCalledTimes(2);
});

it("signs only canonical bytes with no private key crossing the bridge", async () => {
  jest.mocked(native.signCanonical).mockResolvedValue("3044");
  expect(await signObservation({ z: "001", a: null })).toBe("3044");
  expect(native.signCanonical).toHaveBeenCalledWith('{"a":null,"z":"001"}');
});

it("cannot send an invalid native public key", async () => {
  jest.mocked(native.installationPublicKey).mockResolvedValue("bad");
  const send = jest.spyOn(global, "fetch");
  await expect(ensureInstallation("account", "token")).rejects.toThrow();
  expect(send).not.toHaveBeenCalled();
});
