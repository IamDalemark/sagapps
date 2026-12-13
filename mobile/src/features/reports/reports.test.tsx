import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { Share } from "react-native";
import { requestId } from "../../../modules/radio";
import Reports from "../../app/reports";

const mockSessionState = {
  signedIn: true,
  accessToken: jest.fn(async () => "buyer-token"),
};

jest.mock("expo-router", () => ({
  Link: jest.requireActual("react-native").Text,
}));
jest.mock("../../../modules/radio", () => ({ requestId: jest.fn() }));
jest.mock("../identity/Session", () => ({
  useSession: () => mockSessionState,
}));

const origin = "https://pilot.example";
const originalUrl = process.env.EXPO_PUBLIC_API_URL;
const area = "876875202ffffff";
const week = "2026-12-14";

const availablePreview = {
  area,
  week,
  status: "available",
  release: {
    id: "00000000-0000-0000-0000-0000000003e7",
    version: 1,
    method: "visible-slices-v1",
    cutoff: "2026-12-23T16:00:00Z",
    generated_at: "2026-12-23T17:00:00Z",
    digest: "0xdeadbeef",
    delayed: false,
  },
  configured_cell_count: 4,
  publishable_cell_count: 3,
  has_publishable_metrics: true,
  sellable: true,
  checkout_enabled: true,
  offers: [
    { sku: "area-week", centavos: 50000, label: "Single week report (simulated)", simulated: true, duration_days: 30 },
  ],
  limitations: ["Self-selected pilot participants."],
};

const quoteExpiry = new Date(Date.now() + 600_000).toISOString();
const orderReply = (fields = {}) => ({
  id: "12345678-5678-4123-8234-123456789abc",
  simulated: true,
  status: "pending",
  area,
  week,
  sku: "area-week",
  duration_days: 30,
  centavos: 50000,
  expires_at: quoteExpiry,
  policy_version: "pilot-v1",
  entitlement_id: null,
  ...fields,
});

const suppressedMetric = { value: null, count: null, evidence: "insufficient_data" as const };
const reportRun = {
  id: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
  grant_id: "98765432-1111-4222-8333-444455556666",
  area,
  week,
  release_id: availablePreview.release.id,
  methodology_version: 1,
  digest: "0xreportdigest",
  status: "ready",
  created_at: "2026-12-23T17:05:00Z",
  report: {
    methodology_version: 1,
    limitations: ["Self-selected pilot participants.", "Slices with fewer than 5 distinct contributors are suppressed."],
    release: availablePreview.release,
    params: { area, week, carriers: ["DITO", "Globe", "Smart"], band: null, context: null, metric: null },
    configured_cell_count: 4,
    publishable_cell_count: 3,
    carrier_columns: {
      Globe: {
        week,
        count_unit: "observations_across_slices",
        median_method: "median_of_visible_slice_medians",
        service_method: "summed_failures_over_summed_observations",
        metrics: {
          service: { value: 0, count: 15, evidence: "sufficient_evidence", status: "mostly_available" },
          download_mbps: { value: 5, count: 15, evidence: "sufficient_evidence" },
          upload_mbps: { value: 2, count: 15, evidence: "sufficient_evidence" },
          latency_ms: { value: 40, count: 15, evidence: "sufficient_evidence" },
          lte_rsrp_dbm: { value: -95, count: 15, evidence: "sufficient_evidence" },
          nr_ss_rsrp_dbm: suppressedMetric,
        },
      },
      Smart: {
        week,
        count_unit: "observations_across_slices",
        median_method: "median_of_visible_slice_medians",
        service_method: "summed_failures_over_summed_observations",
        metrics: {
          service: { value: 60, count: 10, evidence: "sufficient_evidence", status: "intermittent" },
          download_mbps: { value: 12, count: 5, evidence: "limited_evidence" },
          upload_mbps: { value: 4, count: 5, evidence: "limited_evidence" },
          latency_ms: { value: 25, count: 5, evidence: "limited_evidence" },
          lte_rsrp_dbm: { value: -88, count: 5, evidence: "limited_evidence" },
          nr_ss_rsrp_dbm: suppressedMetric,
        },
      },
      DITO: {
        week,
        count_unit: "observations_across_slices",
        median_method: "median_of_visible_slice_medians",
        service_method: "summed_failures_over_summed_observations",
        metrics: {
          service: { ...suppressedMetric, status: null },
          download_mbps: suppressedMetric,
          upload_mbps: suppressedMetric,
          latency_ms: suppressedMetric,
          lte_rsrp_dbm: suppressedMetric,
          nr_ss_rsrp_dbm: suppressedMetric,
        },
      },
    },
    dead_zones: [
      {
        cell: "8868752023fffff",
        carrier: "Smart",
        band: 0,
        context: "unknown",
        failure_percent: 100,
        observation_count: 5,
        confidence: "limited_evidence",
        status: "observed_dead_zone",
      },
    ],
    slices: [
      {
        cell: "8868752021fffff",
        carrier: "Globe",
        band: 0,
        context: "unknown",
        metrics: {
          service: { value: 0, count: 5, evidence: "limited_evidence", status: "mostly_available" },
          download_mbps: { value: 5, count: 5, evidence: "limited_evidence" },
          upload_mbps: { value: 2, count: 5, evidence: "limited_evidence" },
          latency_ms: { value: 40, count: 5, evidence: "limited_evidence" },
          lte_rsrp_dbm: { value: -95, count: 5, evidence: "limited_evidence" },
          nr_ss_rsrp_dbm: suppressedMetric,
        },
      },
    ],
    carrier_comparisons: [
      {
        carrier_a: "Globe",
        carrier_b: "Smart",
        metric: "download",
        metric_name: "download_mbps",
        unit: "Mbps",
        comparable: true,
        intersection_size: 1,
        overlapping_cells: ["8868752021fffff"],
        carrier_a_value: 5,
        carrier_a_count: 5,
        carrier_b_value: 12,
        carrier_b_count: 5,
        better_carrier: "Smart",
        status: "comparable",
      },
      {
        carrier_a: "DITO",
        carrier_b: "Globe",
        metric: "download",
        metric_name: "download_mbps",
        unit: "Mbps",
        comparable: false,
        intersection_size: 0,
        overlapping_cells: [],
        carrier_a_value: null,
        carrier_a_count: null,
        carrier_b_value: null,
        carrier_b_count: null,
        better_carrier: null,
        status: "no_comparable_evidence",
      },
    ],
    peak_comparisons: [
      {
        cell: "8868752021fffff",
        carrier: "Globe",
        context: "unknown",
        metric: "download",
        metric_name: "download_mbps",
        unit: "Mbps",
        bands: [
          { band: 0, band_label: "00:00-06:00 PHT", value: 5, count: 5, confidence: "limited_evidence" },
          { band: 2, band_label: "12:00-18:00 PHT", value: 2, count: 5, confidence: "limited_evidence" },
        ],
        best_band: 0,
        worst_band: 2,
      },
    ],
    report_digest: "0xreportdigest",
  },
};

const sampleCsv =
  "release_id,week_start,area,cell,carrier,band,context,metric,unit,value,sample_count,confidence,status\n" +
  "00000000-0000-0000-0000-0000000003e7,2026-12-14,876875202ffffff,8868752021fffff,Globe,0,unknown,download_mbps,Mbps,5.0,5,limited_evidence,published\n";

beforeEach(() => {
  mockSessionState.signedIn = true;
  mockSessionState.accessToken.mockImplementation(async () => "buyer-token");
  process.env.EXPO_PUBLIC_API_URL = origin;
  let seq = 0;
  jest.mocked(requestId).mockImplementation(() => `req-${++seq}`);
});

afterEach(() => {
  if (originalUrl === undefined) delete process.env.EXPO_PUBLIC_API_URL;
  else process.env.EXPO_PUBLIC_API_URL = originalUrl;
});

it("previews evidence, purchases, renders accessible comparisons, and exports the exact CSV", async () => {
  const share = jest.spyOn(Share, "share").mockResolvedValue({ action: "sharedAction" });
  const fetcher = jest.spyOn(global, "fetch").mockImplementation(async (input) => {
    const url = String(input);
    if (url.endsWith("/v1/reports?limit=25")) {
      return new Response(JSON.stringify({ runs: [] }), { status: 200 });
    }
    if (url.includes("/v1/reports/preview")) {
      return new Response(JSON.stringify(availablePreview), { status: 200 });
    }
    if (url.endsWith("/v1/orders")) {
      return new Response(JSON.stringify(orderReply()), { status: 200 });
    }
    if (url.includes("/v1/orders/") && url.endsWith("/simulate")) {
      return new Response(
        JSON.stringify(orderReply({ status: "confirmed", entitlement_id: reportRun.grant_id })),
        { status: 200 },
      );
    }
    if (url.endsWith("/v1/reports")) {
      return new Response(JSON.stringify(reportRun), { status: 201 });
    }
    if (url.endsWith(`/v1/reports/${reportRun.id}/csv`)) {
      return new Response(sampleCsv, { status: 200, headers: { "Content-Type": "text/csv; charset=utf-8" } });
    }
    return new Response(null, { status: 404 });
  });

  render(<Reports />);

  fireEvent.press(screen.getByText("Preview evidence"));
  expect(await screen.findByText("Available for simulated purchase")).toBeVisible();
  expect(screen.getByText(/3 of 4 configured cells/)).toBeVisible();

  fireEvent.press(screen.getByText("Quote one week"));
  expect(await screen.findByText("PHP 500.00")).toBeVisible();
  expect(screen.queryByText("Quote area pass")).toBeNull();

  fireEvent.press(screen.getByText("Confirm simulation"));

  expect(await screen.findByText("Authorized area report")).toBeVisible();
  expect(screen.getByText(/8868752023fffff · Smart/)).toBeVisible();
  expect(screen.getByText(/Overlapping visible slices: 1 \(8868752021fffff\)/)).toBeVisible();
  expect(screen.getByText(/No comparable evidence \(0 overlapping visible slices\)/)).toBeVisible();
  expect(screen.getAllByText(/Insufficient data \(suppressed\)/).length).toBeGreaterThan(0);

  fireEvent.press(screen.getByLabelText("Export report as CSV"));
  await waitFor(() => expect(share).toHaveBeenCalledWith({
    title: `sagapps-report-${area}-${week}.csv`,
    message: sampleCsv,
  }));
  expect(fetcher).toHaveBeenCalledWith(
    `${origin}/v1/reports/${reportRun.id}/csv`,
    expect.objectContaining({ headers: { Authorization: "Bearer buyer-token" } }),
  );
});

it.each([
  ["insufficient_evidence", /Insufficient evidence for purchase/],
  ["delayed", /Checkout disabled while release is delayed/],
  ["quarantined", /Checkout disabled because this release is quarantined/],
])("disables checkout when preview status is %s", async (status, reason) => {
  jest.spyOn(global, "fetch").mockImplementation(async (input) => {
    const url = String(input);
    if (url.endsWith("/v1/reports?limit=25")) {
      return new Response(JSON.stringify({ runs: [] }), { status: 200 });
    }
    return new Response(
      JSON.stringify({ ...availablePreview, status, sellable: false, checkout_enabled: false, offers: [] }),
      { status: 200 },
    );
  });

  render(<Reports />);
  fireEvent.press(screen.getByText("Preview evidence"));
  expect(await screen.findByText(reason)).toBeVisible();
  expect(screen.queryByText("Quote one week")).toBeNull();
});

it("retries failed report creation with the same idempotency key and clears paid content on revocation or sign-out", async () => {
  let postCount = 0;
  const fetcher = jest.spyOn(global, "fetch").mockImplementation(async (input, init) => {
    const url = String(input);
    if (url.endsWith("/v1/reports?limit=25")) {
      return new Response(JSON.stringify({ runs: [] }), { status: 200 });
    }
    if (url.endsWith("/v1/reports") && init?.method === "POST") {
      postCount += 1;
      if (postCount === 1) throw new Error("network");
      return new Response(JSON.stringify(reportRun), { status: 201 });
    }
    if (url.endsWith(`/v1/reports/${reportRun.id}/csv`)) {
      return new Response(null, { status: 403 });
    }
    return new Response(null, { status: 404 });
  });

  const view = render(<Reports />);
  fireEvent.press(screen.getByText("Open authorized report"));
  expect(await screen.findByText("Retry loading report")).toBeVisible();
  fireEvent.press(screen.getByText("Retry loading report"));

  expect(await screen.findByText("Authorized area report")).toBeVisible();
  const postCalls = fetcher.mock.calls.filter(
    ([u, i]) => String(u).endsWith("/v1/reports") && i?.method === "POST",
  );
  expect(postCalls).toHaveLength(2);
  expect(postCalls[0]?.[1]?.headers).toEqual(postCalls[1]?.[1]?.headers);

  // Revocation on CSV export blocks download and removes the stale paid report from view.
  fireEvent.press(screen.getByLabelText("Export report as CSV"));
  expect(await screen.findByText(/Access expired or revoked\. Export blocked\./)).toBeVisible();
  expect(screen.queryByText("Authorized area report")).toBeNull();

  // Sign-out clears any remaining paid state.
  mockSessionState.signedIn = false;
  view.rerender(<Reports />);
  expect(screen.queryByText("Authorized report")).toBeNull();
});
