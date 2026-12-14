import { fireEvent, render, screen } from "@testing-library/react-native";
import { Balance, formatSgp } from "./Balance";

jest.mock("expo-router", () => ({
  Link: jest.requireActual("react-native").Text,
  useFocusEffect: (effect: () => void | (() => void)) =>
    jest.requireActual("react").useEffect(effect, [effect]),
}));

const bearer = async () => "owner";
const zero = { open: "0", reserved: "0", paid: "0", reversed: "0" };
const entry = { kind: "base", week: "2026-12-07", amount_micro_sgp: "1000000", reason: "routine",
  status: "awaiting_funding", proof_pending: true, wallet_deadline: "2027-01-01T00:00:00Z" };
const data = {
  wallet_linked: false, totals: { base: { ...zero, open: "1000000" }, bonus: zero, revenue: { ...zero, reserved: "6666667" } },
  items: [entry, { ...entry, kind: "revenue", amount_micro_sgp: "6666667", status: "reserved", reason: "revenue_share", proof_pending: false, wallet_deadline: null }],
  next_cursor: "80",
};

it("renders exact millionths beyond the safe integer range", () => {
  expect(formatSgp("9007199254740993")).toBe("9007199254.740993");
  expect(formatSgp("1")).toBe("0.000001");
  expect(() => formatSgp("1.2")).toThrow();
});

it("keeps delayed, reserved and excluded credits separate and loads older entries", async () => {
  const fetcher = jest.spyOn(global, "fetch").mockResolvedValueOnce(new Response(JSON.stringify(data)))
    .mockResolvedValueOnce(new Response(JSON.stringify({ ...data, next_cursor: null, items: [
      { ...entry, status: "excluded", reason: "routine_daily_cap", amount_micro_sgp: "0", wallet_deadline: null, proof_pending: false },
    ] })));
  render(<Balance origin="https://pilot.example" bearer={bearer} />);
  expect(await screen.findByText(/Awaiting funding/)).toBeVisible();
  expect(screen.getByText(/Wallet settings/)).toBeVisible();
  expect(screen.getByText(/Link by/)).toBeVisible();
  expect(screen.getByText(/Proof pending/)).toBeVisible();
  expect(screen.getByText(/Revenue share · 6.666667/)).toBeVisible();
  expect(screen.queryByText(/^Paid ·/)).toBeNull();
  fireEvent.press(screen.getByText("Older earnings"));
  expect(await screen.findByText(/Daily routine limit/)).toBeVisible();
  expect(fetcher).toHaveBeenLastCalledWith("https://pilot.example/v1/me/earnings?cursor=80",
    expect.objectContaining({ headers: { Authorization: "Bearer owner" } }));
});

it("retries unavailable earnings without inventing a balance", async () => {
  jest.spyOn(global, "fetch").mockRejectedValueOnce(new Error("offline"))
    .mockResolvedValueOnce(new Response(JSON.stringify({ ...data, items: [], wallet_linked: true, next_cursor: null })));
  render(<Balance origin="https://pilot.example" bearer={bearer} />);
  fireEvent.press(await screen.findByText("Retry earnings"));
  expect(await screen.findByText("No earnings yet.")).toBeVisible();
  expect(screen.queryByText(/Wallet settings/)).toBeNull();
});
