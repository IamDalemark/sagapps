import { act, fireEvent, render, screen } from "@testing-library/react-native";
import { requestId } from "../../../modules/radio";
import { Checkout } from "./Checkout";

jest.mock("../../../modules/radio", () => ({ requestId: jest.fn() }));
jest.mock("../identity/Session", () => ({
  useSession: () => ({ signedIn: true, accessToken: async () => "test-token" }),
}));

const origin = "https://pilot.example";
const original = process.env.EXPO_PUBLIC_API_URL;
const onPurchased = jest.fn();
const props = { area: "876875202ffffff", week: "2026-12-07", onPurchased };
const order = {
  id: "12345678-5678-4123-8234-123456789abc",
  simulated: true, status: "pending", area: props.area, week: props.week, sku: "area-week",
  duration_days: 30, centavos: 50_025, policy_version: "pilot-v1", entitlement_id: null,
};
const grant = "98765432-1111-4222-8333-444455556666";
function reply(fields = {}, expiry = Date.now() + 600_000) {
  return new Response(JSON.stringify({ ...order, expires_at: new Date(expiry).toISOString(), ...fields }));
}
const press = (label: string) => fireEvent.press(screen.getByText(label));

beforeEach(() => {
  process.env.EXPO_PUBLIC_API_URL = origin;
  let number = 0;
  jest.mocked(requestId).mockImplementation(() => "request-" + ++number);
});
afterEach(() => {
  jest.useRealTimers();
  if (original === undefined) delete process.env.EXPO_PUBLIC_API_URL;
  else process.env.EXPO_PUBLIC_API_URL = original;
});

it("shows server pricing and retries the same confirmation after a lost response", async () => {
  const expiry = Date.now() + 600_000;
  const send = jest.spyOn(global, "fetch")
    .mockResolvedValueOnce(reply({}, expiry))
    .mockRejectedValueOnce(new Error("private details"))
    .mockResolvedValueOnce(reply({ status: "confirmed", entitlement_id: grant }, expiry));
  render(<Checkout {...props} />);
  expect(screen.getByText(/No money changes hands/)).toBeVisible();
  press("Quote one week");
  expect(await screen.findByText("PHP 500.25")).toBeVisible();
  expect(screen.getByText(/Quote expires .*Manila/)).toBeVisible();
  expect(screen.getByText(/allocated to the week of 2026-12-07/)).toBeVisible();
  expect(send).toHaveBeenCalledWith(origin + "/v1/orders", expect.objectContaining({
    method: "POST", body: JSON.stringify({ sku: "area-week", area: props.area, week: props.week }),
    headers: expect.objectContaining({ Authorization: "Bearer test-token", "Idempotency-Key": "request-1" }),
  }));
  press("Confirm simulation");
  await screen.findByText("Retry confirmation");
  expect(screen.queryByText(/private details|Cancel quote/)).toBeNull();
  press("Retry confirmation");
  await screen.findByText("Simulation confirmed");
  expect(send).toHaveBeenCalledTimes(3);
  for (const [url, init] of send.mock.calls.slice(1)) {
    expect(url).toBe(origin + "/v1/orders/" + order.id + "/simulate");
    expect(init?.body).toBe('{"result":"success"}');
    expect(init?.headers).toMatchObject({ "Idempotency-Key": "request-2" });
  }
  expect(onPurchased).toHaveBeenCalledTimes(1);
});

it("explains pass terms and cancels without granting access", async () => {
  const pass = { sku: "area-pass", centavos: 200_000 };
  const expiry = Date.now() + 600_000;
  const send = jest.spyOn(global, "fetch")
    .mockResolvedValueOnce(reply(pass, expiry))
    .mockResolvedValueOnce(reply({ ...pass, status: "failed" }, expiry));
  render(<Checkout {...props} />);
  press("Quote area pass");
  expect(await screen.findByText("PHP 2,000.00")).toBeVisible();
  expect(screen.getByText(/latest released week/)).toBeVisible();
  expect(screen.getByText(/30 days.*no automatic renewal/i)).toBeVisible();
  press("Cancel quote");
  await screen.findByText("Quote cancelled");
  expect(send.mock.calls[1]?.[1]?.body).toBe('{"result":"failure"}');
  expect(onPurchased).not.toHaveBeenCalled();
});

it("stops confirmation at expiry and resets the quote when the preview changes", async () => {
  jest.useFakeTimers();
  const send = jest.spyOn(global, "fetch").mockResolvedValueOnce(reply({}, Date.now() + 1000));
  const view = render(<Checkout {...props} />);
  press("Quote one week");
  await screen.findByText("Confirm simulation");
  act(() => jest.advanceTimersByTime(1000));
  expect(screen.queryByText("Confirm simulation")).toBeNull();
  expect(screen.getByText(/Quote expired/)).toBeVisible();
  view.rerender(<Checkout {...props} eligible={false} />);
  expect(screen.queryByText("Quote one week")).toBeNull();
  expect(send).toHaveBeenCalledTimes(1);
});

it("retries a lost quote with the original key, then explains a catalog conflict", async () => {
  const send = jest.spyOn(global, "fetch").mockRejectedValueOnce(new Error())
    .mockResolvedValueOnce(new Response(null, { status: 409 }));
  render(<Checkout {...props} />);
  press("Quote area pass");
  fireEvent.press(await screen.findByText("Retry quote"));
  await screen.findByText(/Check the release week/);
  expect(send.mock.calls[0]?.[1]?.headers).toEqual(send.mock.calls[1]?.[1]?.headers);
  expect(onPurchased).not.toHaveBeenCalled();
});

it.each([{ area: "foreign" }, { simulated: false }, { centavos: -1 }])(
  "never confirms mismatched terms", async fields => {
    jest.spyOn(global, "fetch").mockResolvedValueOnce(reply(fields));
    render(<Checkout {...props} />);
    press("Quote one week");
    await screen.findByText("Retry quote");
    expect(screen.queryByText("Confirm simulation")).toBeNull();
    expect(onPurchased).not.toHaveBeenCalled();
  },
);

it.each([401, 403])("prevents unauthorized checkout (%i)", async status => {
  jest.spyOn(global, "fetch").mockResolvedValueOnce(new Response(null, { status }));
  render(<Checkout {...props} />);
  press("Quote one week");
  expect(await screen.findByText(/authorized buyer/)).toBeVisible();
  expect(onPurchased).not.toHaveBeenCalled();
});

it("never carries a pending quote to a different week", async () => {
  jest.spyOn(global, "fetch").mockResolvedValueOnce(reply());
  const view = render(<Checkout {...props} />);
  press("Quote one week");
  await screen.findByText("Confirm simulation");
  view.rerender(<Checkout {...props} week="2026-11-30" />);
  expect(screen.queryByText("Confirm simulation")).toBeNull();
  expect(screen.getByText("Quote one week")).toBeVisible();
});
