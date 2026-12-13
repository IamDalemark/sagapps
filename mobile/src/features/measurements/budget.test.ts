import { probeAllowance, reserveProbe } from "./budget";

jest.mock("expo-secure-store", () => {
  const storage = new Map<string, string>();
  return {
    getItemAsync: jest.fn(async (key: string) => storage.get(key) ?? null),
    setItemAsync: jest.fn(async (key: string, value: string) => storage.set(key, value)),
  };
});

const MiB = 1024 * 1024;
const dayStart = new Date("2026-12-13T16:00:00Z");

beforeEach(() => {
  jest.useFakeTimers();
  jest.setSystemTime(dayStart);
});
afterEach(() => jest.useRealTimers());

it("retains interrupted reservations across a restart and isolates installations", async () => {
  expect(await reserveProbe(5 * MiB, false, "interrupted")).not.toBeNull();
  let reloaded: typeof import("./budget");
  jest.isolateModules(() => { reloaded = jest.requireActual("./budget"); });
  expect(await reloaded!.probeAllowance("interrupted")).toMatchObject({ remainingBytes: 0 });
  expect(await reloaded!.reserveProbe(1, false, "interrupted")).toBeNull();
  expect(await reloaded!.reserveProbe(1, false, "another")).not.toBeNull();
});

it("does not overbook concurrent requests and refunds unused bytes exactly once", async () => {
  const [first, second] = await Promise.all([
    reserveProbe(4 * MiB, false, "concurrent"), reserveProbe(4 * MiB, false, "concurrent"),
  ]);
  expect(first).not.toBeNull();
  expect(second).toBeNull();
  await expect(first?.settle(5 * MiB)).rejects.toThrow("Invalid probe byte count");
  await Promise.all([first?.settle(MiB), first?.settle(MiB)]);
  expect(await probeAllowance("concurrent")).toMatchObject({ remainingBytes: 4 * MiB });
});

it("caps automatic probes at four and maintains the spacing between tests", async () => {
  for (let hour = 0; hour <= 6; hour += 2) {
    jest.setSystemTime(dayStart.getTime() + hour * 3600_000);
    expect(await reserveProbe(1024, true, "automatic")).not.toBeNull();
    expect(await reserveProbe(1024, true, "automatic")).toBeNull();
  }
  jest.setSystemTime(dayStart.getTime() + 8 * 3600_000);
  expect(await reserveProbe(1, true, "automatic")).toBeNull();
  expect(await reserveProbe(1, false, "automatic")).not.toBeNull();
  expect(await probeAllowance("automatic")).toMatchObject({
    automaticRemaining: 0, nextAutomaticAt: dayStart.getTime() + 24 * 3600_000,
  });
});

it("resets bytes at Manila midnight and preserves automatic spacing over the day boundary", async () => {
  jest.setSystemTime(dayStart.getTime() - 60_000);
  const previous = await reserveProbe(5 * MiB, true, "midnight");
  jest.setSystemTime(dayStart);
  expect(await reserveProbe(1, true, "midnight")).toBeNull();
  expect(await reserveProbe(3 * MiB, false, "midnight")).not.toBeNull();
  await previous?.settle(100);
  expect(await probeAllowance("midnight")).toMatchObject({ remainingBytes: 2 * MiB, automaticRemaining: 4 });
  jest.setSystemTime(dayStart.getTime() + 2 * 3600_000);
  expect(await reserveProbe(1, true, "midnight")).not.toBeNull();
});
