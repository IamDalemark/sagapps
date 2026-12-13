import * as Location from "expo-location";
import { diagnoseRadio, powerAllowed } from "../../../modules/radio";
import { capture, captureReading, measured, type CaptureOptions } from "./capture";
import { canCapture } from "../identity/collection";
import { runProbe } from "./probe";

jest.mock("../identity/collection", () => ({ canCapture:jest.fn() }));
jest.mock("./probe", () => ({ runProbe: jest.fn() }));
jest.mock("../../../modules/radio", () => ({ powerAllowed:jest.fn(), diagnoseRadio:jest.fn(),requestId:()=>"reading" }));
jest.mock("expo-location", () => ({
  Accuracy: { High:4 }, getForegroundPermissionsAsync:jest.fn(),getCurrentPositionAsync:jest.fn(),
}));
const cell = "886875202bfffff";
const config: CaptureOptions = {
  member:{ id:"one",enrolled:true,consent:{manual:true,background:false,probes:false,revision:2} },
  installationId:"installed",automatic:false,context:"indoor",allowedCells:[cell],carrierAliases:{globe:"Globe"},
  signal:new AbortController().signal,
};
const radio = {
  state:"available",operator:"Globe",radio:"LTE",signalDbm:-91,signalType:"lte_rsrp",
  signalAgeMs:200,route:"cellular",routeToken:"alpha",simReady:true,
} as const;
const fix = { coords: { latitude:10.72,longitude:122.54,accuracy:55.2 } };
const read = jest.mocked(diagnoseRadio);
const location = jest.mocked(Location.getCurrentPositionAsync);
const permission = jest.mocked(Location.getForegroundPermissionsAsync);
beforeEach(() => {
  jest.mocked(canCapture).mockResolvedValue(true);
  jest.mocked(powerAllowed).mockResolvedValue(true);
  read.mockResolvedValue(radio);
  permission.mockResolvedValue({ granted:true,android:{accuracy:"fine"} } as Location.LocationPermissionResponse);
  location.mockResolvedValue({...fix,timestamp:Date.now()} as Location.LocationObject);
});

it("retains only H3 cell and rounded accuracy; route changes block probes", async () => {
  const sample = await capture(config);
  if (sample.kind !== "sample") throw new Error("missing sample");
  expect(sample.passive).toMatchObject({cell,accuracy_m:56,signal_type:"lte_rsrp",signal_dbm:-91,outcome:"signal_only"});
  expect(JSON.stringify(sample)).not.toMatch(/latitude|longitude|10\.72|122\.54|alpha/);
  expect(await sample.stableCellular()).toBe(true);
  read.mockResolvedValue({...radio,routeToken:"beta"});
  expect(await sample.stableCellular()).toBe(false);
});

it.each(["wifi","vpn","unknown"] as const)("allows passive NR on %s but never a probe", async route => {
  read.mockResolvedValue({...radio,route,signalType:"nr_ss_rsrp",radio:"NR"});
  const sample = await capture(config);
  if (sample.kind !== "sample") throw new Error("missing sample");
  expect(sample.passive?.signal_type).toBe("nr_ss_rsrp");
  expect(await sample.stableCellular()).toBe(false);
});

it.each([60001,-1,undefined])("nulls stale or undated readings (%s)", async signalAgeMs => {
  read.mockResolvedValue({...radio,signalAgeMs});
  const sample = await capture(config);
  if (sample.kind !== "sample") throw new Error("missing sample");
  expect(sample.passive).toBeNull();
  const payload = measured(sample.base,{probe_id:"test",download_kbps:1,upload_kbps:2,latency_ms:3});
  expect(payload).toMatchObject({signal_type:null,signal_dbm:null,null_reason:"signal_unavailable"});
});

it.each([{state:"roaming"},{state:"airplane_mode"},{state:"data_disabled"},{state:"unavailable"},
  {simReady:false},{operator:"unsupported"}] as const)("rejects ineligible radios %#", async fields => {
  read.mockResolvedValue({...radio,...fields});
  expect((await capture(config)).kind).toBe("skipped");
});

it("requires consent and precise permission before a location fix", async () => {
  jest.mocked(canCapture).mockResolvedValueOnce(false);
  expect((await capture(config)).kind).toBe("skipped");
  expect(permission).not.toHaveBeenCalled();
  permission.mockResolvedValue({ granted:true,android:{accuracy:"coarse"} } as Location.LocationPermissionResponse);
  expect((await capture(config)).kind).toBe("skipped");
  expect(location).not.toHaveBeenCalled();
});

it("rejects stale, inaccurate, out-of-area and future fixes", async () => {
  for (const [age,accuracy] of [[60001,10],[0,100.01],[-10000,1]] as const) {
    location.mockResolvedValueOnce({coords:{...fix.coords,accuracy},timestamp:Date.now()-age} as Location.LocationObject);
    expect((await capture(config)).kind).toBe("skipped");
  }
  expect((await capture({...config,allowedCells:[]})).kind).toBe("skipped");
});

it("blocks capture when power is restricted", async () => {
  jest.mocked(powerAllowed).mockResolvedValueOnce(false);
  expect(await capture(config)).toEqual({ kind: "skipped", reason: "power" });
  expect(location).not.toHaveBeenCalled();
});

it("keeps the passive result after a failed active probe", async () => {
  jest.mocked(runProbe).mockResolvedValueOnce({ kind: "inconclusive", reason: "timeout" });
  expect(await captureReading({ ...config, activeTest: true, token: "token" })).toMatchObject({
    kind: "reading", payload: { outcome: "signal_only", probe_id: null },
  });
  expect(runProbe).toHaveBeenCalledTimes(1);
});

it("requires separate consent for automatic active tests", async () => {
  const member = { ...config.member, consent: { ...config.member.consent, background: true } };
  expect(await captureReading({ ...config, member, automatic: true, activeTest: true, token: "token" }))
    .toMatchObject({ kind: "reading", payload: { context: "unknown", outcome: "signal_only" } });
  expect(runProbe).not.toHaveBeenCalled();
});
