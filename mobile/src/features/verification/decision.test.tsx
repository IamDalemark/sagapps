import { fireEvent, render, screen } from "@testing-library/react-native";
import { Decision } from "./Decision";

const scope = { origin: "https://pilot.example", account: "member" };
const readingId = "00000000-0000-4000-8000-000000000011";
const accessToken = async () => "session";

it("requests a decision on demand and shows eligible fields without peer details", async () => {
  const send = jest.spyOn(global, "fetch").mockResolvedValue(new Response(JSON.stringify({
    reading_id: readingId, state: "verified", reason: "independent_corroboration",
    deadline: "2026-12-15T04:00:00Z",
    eligible_fields: ["service_available", "download_kbps", "upload_kbps", "latency_ms", "unknown"],
    peer_ids: ["private peer id"], peer_count: 2,
  })));
  render(<Decision scope={scope} readingId={readingId} accessToken={accessToken} />);
  expect(send).not.toHaveBeenCalled();
  fireEvent.press(screen.getByRole("button", { name: "View verification" }));
  expect(await screen.findByText("Verified")).toBeVisible();
  expect(screen.getByText("Verified fields · Service status, Download speed, Upload speed, Latency")).toBeVisible();
  expect(screen.getByText(/Review deadline .* Manila time/)).toBeVisible();
  expect(screen.queryByText(/private peer id/)).toBeNull();
  expect(send).toHaveBeenCalledWith(scope.origin + "/v1/me/decisions?reading_id=" + readingId,
    expect.objectContaining({ headers: { Authorization: "Bearer session" } }));
});

it("treats an absent decision as waiting and retries a transient request error", async () => {
  jest.spyOn(global, "fetch").mockRejectedValueOnce(new TypeError("offline"))
    .mockResolvedValueOnce(new Response(null, { status: 404 }));
  render(<Decision scope={scope} readingId={readingId} accessToken={accessToken} />);
  fireEvent.press(screen.getByRole("button", { name: "View verification" }));
  fireEvent.press(await screen.findByRole("button", { name: "Verification unavailable. Try again" }));
  expect(await screen.findByText("Waiting for the first verification check.")).toBeVisible();
});
