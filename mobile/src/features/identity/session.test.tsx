import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react-native";
import * as store from "expo-secure-store";
import Account from "../../app/account";
import { SessionProvider, useSession } from "./Session";
import { bindCollection } from "./collection";

jest.mock("expo-secure-store", () => ({
  getItemAsync: jest.fn(),
  setItemAsync: jest.fn(),
  deleteItemAsync: jest.fn(),
}));
jest.mock("expo-router", () => ({ Link: jest.requireActual("react-native").Text }));

const origin = "https://test.example";
const url = origin + "/v1/auth/";
const pair = { access_token: "access", refresh_token: "rotated" };
const saved = { origin, refresh_token: "old", expires: Date.now() + 86400000 };
const response = (status: number, data?: object) =>
  new Response(data ? JSON.stringify(data) : null, { status });
const show = () => render(<SessionProvider><Account /></SessionProvider>);
const press = async (name: string) => {
  await waitFor(() => expect(screen.getByRole("button", { name })).toBeEnabled());
  fireEvent.press(screen.getByRole("button", { name }));
};
const fill = (name: string, value: string) =>
  fireEvent.changeText(screen.getByLabelText(name), value);
const email = "test@example.invalid";
const password = "testing-only-password";
const original = process.env.EXPO_PUBLIC_API_URL;

beforeEach(() => {
  process.env.EXPO_PUBLIC_API_URL = origin;
  jest.mocked(store.getItemAsync).mockResolvedValue(null);
});
afterEach(() => {
  if (original === undefined) delete process.env.EXPO_PUBLIC_API_URL;
  else process.env.EXPO_PUBLIC_API_URL = original;
});

it("registers, verifies leading zeros, signs in and signs out without a map token", async () => {
  const send = jest.spyOn(global, "fetch")
    .mockResolvedValueOnce(response(202))
    .mockResolvedValueOnce(response(204))
    .mockResolvedValueOnce(response(200, pair))
    .mockResolvedValueOnce(response(204));
  show();
  await press("Create account");
  fill("Email", email);
  fill("Password", password);
  await press("Send code");
  await screen.findByLabelText("Verification code");
  fill("Verification code", "001234");
  await press("Verify email");
  expect(await screen.findByText("Email verified. Sign in to continue.")).toBeVisible();
  fill("Password", password);
  await press("Sign in");
  await press("Sign out");
  await waitFor(() => expect(store.deleteItemAsync).toHaveBeenCalled());
  expect(send.mock.calls.map(([endpoint, options]) => [endpoint, options?.method, JSON.parse(String(options?.body))])).toEqual([
    [url+"register","POST",{ email, password }],
    [url+"verify","POST",{ email, code: "001234" }],
    [url+"login","POST",{ email, password }],
    [url+"logout","POST",{ refresh_token: "rotated" }],
  ]);
  expect(JSON.stringify(jest.mocked(store.setItemAsync).mock.calls)).not.toContain(password);
});

it("rotates saved credentials before restoring a session", async () => {
  jest.mocked(store.getItemAsync).mockResolvedValue(JSON.stringify(saved));
  const send = jest.spyOn(global, "fetch").mockResolvedValue(response(200, pair));
  show();
  expect(await screen.findByText("Sign out")).toBeVisible();
  expect(send).toHaveBeenCalledWith(url+"refresh", expect.objectContaining({
    body: JSON.stringify({refresh_token:"old"}), credentials: "omit",
  }));
  const payload = jest.mocked(store.setItemAsync).mock.calls[0]![1];
  expect(JSON.parse(payload)).toEqual({origin, refresh_token:"rotated",expires:expect.any(Number)});
});

it("retains queued work when a saved session cannot refresh offline", async () => {
  const stop = jest.fn();
  const discard = jest.fn();
  const unbind = bindCollection({ stop, discard });
  try {
    jest.mocked(store.getItemAsync).mockResolvedValue(JSON.stringify(saved));
    const offline = jest.spyOn(global, "fetch").mockRejectedValue(new TypeError("offline"));
    const { result } = renderHook(useSession, { wrapper: SessionProvider });
    await waitFor(() => expect(offline).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(result.current.busy).toBe(false));
    expect(stop).not.toHaveBeenCalled();
    expect(discard).not.toHaveBeenCalled();
    expect(store.deleteItemAsync).not.toHaveBeenCalled();
  } finally {
    unbind();
  }
});

it.each([401, 403])("clears revoked credentials on %i", async status => {
  jest.mocked(store.getItemAsync).mockResolvedValue(JSON.stringify(saved));
  jest.spyOn(global, "fetch").mockResolvedValue(response(status));
  show();
  expect(await screen.findByText("Sign in")).toBeVisible();
  expect(store.deleteItemAsync).toHaveBeenCalled();
});

it.each([{...saved,expires:1},{...saved,origin:"https://other.example"}])(
  "rejects expired and wrong-origin credentials locally", async data => {
    jest.mocked(store.getItemAsync).mockResolvedValue(JSON.stringify(data));
    const send = jest.spyOn(global, "fetch");
    show();
    await waitFor(() => expect(store.deleteItemAsync).toHaveBeenCalled());
    expect(send).not.toHaveBeenCalled();
  },
);

it("never displays server diagnostics or echoes private values after rejection", async () => {
  jest.spyOn(global, "fetch").mockResolvedValue(response(400,{message:"sensitive"}));
  show();
  await screen.findByRole("button",{name:"Sign in"});
  fill("Email",email);
  fill("Password",password);
  await press("Sign in");
  expect(await screen.findByText("Check your email and password and try again.")).toBeVisible();
  expect(screen.queryByText("sensitive")).toBeNull();
  expect(screen.queryByDisplayValue(password)).toBeNull();
  expect(store.setItemAsync).not.toHaveBeenCalled();
});

it("shares a single refresh between concurrent calls when access expires", async () => {
  const time = Date.now();
  const clock = jest.spyOn(Date, "now").mockReturnValue(time);
  jest.mocked(store.getItemAsync).mockResolvedValueOnce(JSON.stringify(saved))
    .mockResolvedValueOnce(JSON.stringify({ ...saved, refresh_token: "rotated" }));
  const send = jest.spyOn(global, "fetch")
    .mockResolvedValueOnce(response(200, pair))
    .mockResolvedValueOnce(response(200, { access_token: "second", refresh_token: "next" }));
  const { result } = renderHook(useSession, { wrapper: SessionProvider });
  await waitFor(() => expect(result.current.signedIn).toBe(true));
  expect(await result.current.accessToken()).toBe("access");
  clock.mockReturnValue(time + 15 * 60_000);
  await act(async () => {
    const tokens = await Promise.all([result.current.accessToken(), result.current.accessToken()]);
    expect(tokens).toEqual(["second", "second"]);
  });
  expect(send).toHaveBeenCalledTimes(2);
  expect(send).toHaveBeenLastCalledWith(url + "refresh", expect.objectContaining({
    body: JSON.stringify({ refresh_token: "rotated" }),
  }));
});

it("clears local credentials even when remote sign-out fails", async () => {
  jest.mocked(store.getItemAsync).mockResolvedValue(JSON.stringify(saved));
  jest.spyOn(global, "fetch").mockResolvedValueOnce(response(200, pair))
    .mockRejectedValueOnce(new Error("sensitive"));
  show();
  await press("Sign out");
  expect(await screen.findByText(/couldn’t confirm sign-out/)).toBeVisible();
  expect(store.deleteItemAsync).toHaveBeenCalled();
  expect(screen.queryByText("Sign out")).toBeNull();
});

it("refuses a session when rotated credentials cannot be stored", async () => {
  jest.mocked(store.getItemAsync).mockResolvedValue(JSON.stringify(saved));
  jest.mocked(store.setItemAsync).mockRejectedValueOnce(new Error("sensitive"));
  jest.spyOn(global, "fetch").mockResolvedValue(response(200, pair));
  show();
  await waitFor(() => expect(store.deleteItemAsync).toHaveBeenCalled());
  expect(screen.queryByText("Sign out")).toBeNull();
  expect(screen.queryByText("sensitive")).toBeNull();
});

it("leaves a route back to the map when account settings are missing", () => {
  delete process.env.EXPO_PUBLIC_API_URL;
  const send = jest.spyOn(global, "fetch");
  show();
  expect(screen.getByText(/Coverage map/)).toBeVisible();
  expect(screen.getByText(/unavailable in this build/)).toBeVisible();
  expect(send).not.toHaveBeenCalled();
});
