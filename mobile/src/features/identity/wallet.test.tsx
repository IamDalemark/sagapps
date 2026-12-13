import { act, fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import * as Linking from "expo-linking";
import { requestId } from "../../../modules/radio";
import { AuthError } from "../../api";
import { redirectSystemPath } from "../../app/+native-intent";
import { memberRequest } from "./member";
import { Wallet } from "./Wallet";

jest.mock("expo-linking", () => ({ openURL: jest.fn(), addEventListener: jest.fn() }));
jest.mock("../../../modules/radio", () => ({ requestId: jest.fn() }));
jest.mock("./member");

const send = jest.mocked(memberRequest);
const open = jest.mocked(Linking.openURL);
const memberId = "account";
const first = "753ef900-6ac4-46a1-bf1b-d7f7ef5ad2b2";
const second = "28cadc9a-825c-4d2b-b766-b33023824f38";
const id = "1adf4f25-e71c-4cb5-94b5-f493dcb5eaf4";
const address = "0x1111111111111111111111111111111111112222";
const masked = "0x1111…2222";
const signature = "0x" + "f1".repeat(65);
const callback = "sagapps://wallet-callback/";
const selected = (state: string) => callback + "selected?state=" + state + "&address=" + address;
const signed = (state: string, challenge = id) =>
  callback + "signed?state=" + state + "&challenge_id=" + challenge + "&signature=" + signature;

let receive: (event: { url: string }) => void;
const reply = async (url: string) => await act(async () => receive({ url }));

function makeChallenge(start = Date.now()) {
  return {
    challenge_id: id,
    message: [
      "localhost wants you to sign in with your Ethereum account:", address, "",
      "Link this test wallet to Sagapps for future test payouts.", "",
      "URI: https://localhost/v1/me/wallet/confirm", "Version: 1", "Chain ID: 31337",
      "Nonce: " + id.replace(/-/g, ""), "Issued At: " + new Date(start).toISOString(),
      "Expiration Time: " + new Date(start + 300_000).toISOString(),
    ].join("\n"),
  };
}

function scene(wallet: string | null = null) {
  const onStatusSaved = jest.fn();
  const view = render(<Wallet memberId={memberId} initialWallet={wallet}
    accessToken={async () => "access"} onStatusSaved={onStatusSaved} />);
  return { ...view, onStatusSaved };
}

async function press(name: string) {
  await act(async () => fireEvent.press(screen.getByRole("button", { name })));
}

beforeEach(() => {
  send.mockReset();
  open.mockReset().mockResolvedValue(true);
  jest.mocked(requestId).mockReset().mockReturnValueOnce(first).mockReturnValueOnce(second);
  jest.mocked(Linking.addEventListener).mockImplementation((_, fn) => {
    receive = fn;
    return { remove: jest.fn() } as unknown as ReturnType<typeof Linking.addEventListener>;
  });
});

it("explains public visibility before linking and hands off only the exact current challenge", async () => {
  const challenge = makeChallenge();
  send.mockResolvedValueOnce(challenge).mockResolvedValueOnce({ linked: true })
    .mockResolvedValueOnce({ id: memberId, wallet: masked });
  const { onStatusSaved } = scene();
  expect(screen.getByText(/publicly visible on-chain/)).toBeVisible();
  expect(open).not.toHaveBeenCalled();
  await press("Link test wallet");
  await waitFor(() => expect(open).toHaveBeenCalledWith("sagapps-test-wallet://select?state=" + first));
  await reply(selected(first));
  expect(send).toHaveBeenCalledWith("access", "POST", "/wallet/challenge", { address });
  expect(open).toHaveBeenLastCalledWith("sagapps-test-wallet://sign?state=" + first +
    "&challenge_id=" + id + "&message=" + encodeURIComponent(challenge.message));
  await reply(signed(first, second));
  expect(screen.getByText(/reply is no longer active/)).toBeVisible();
  expect(send).toHaveBeenCalledTimes(1);
  await reply(signed(first));
  expect(send).toHaveBeenCalledWith("access", "POST", "/wallet/confirm", { challenge_id: id, signature });
  expect(screen.getByText("Linked wallet " + masked)).toBeVisible();
  expect(onStatusSaved).toHaveBeenCalledWith(masked);
  expect(screen.queryByText(new RegExp(address))).toBeNull();
  await reply(signed(first));
  expect(send).toHaveBeenCalledTimes(3);
});

it("cancels from Settings and ignores a delayed reply while a new attempt is active", async () => {
  scene();
  await press("Link test wallet");
  await waitFor(() => expect(open).toHaveBeenCalledTimes(1));
  await press("Cancel wallet link");
  expect(screen.getByText("Wallet link cancelled.")).toBeVisible();
  await press("Link test wallet");
  await waitFor(() => expect(open).toHaveBeenCalledTimes(2));
  await reply(selected(first));
  expect(screen.getByText(/reply is no longer active/)).toBeVisible();
  expect(send).not.toHaveBeenCalled();
  await reply(callback + "cancelled?state=" + second);
  expect(screen.getByText("Wallet link cancelled.")).toBeVisible();
});

it.each([
  ["wrong chain", (text: string) => text.replace("31337", "1")],
  ["wrong domain", (text: string) => text.replace("localhost", "other.example")],
  ["wrong signer", (text: string) => text.replace(address, "0x" + "3".repeat(40))],
  ["wrong nonce", (text: string) => text.replace("Nonce: ", "Nonce: other")],
])("rejects a challenge with %s before opening the signer", async (_, change) => {
  const challenge = makeChallenge();
  send.mockResolvedValueOnce({ ...challenge, message: change(challenge.message) });
  scene();
  await press("Link test wallet");
  await waitFor(() => expect(open).toHaveBeenCalledTimes(1));
  await reply(selected(first));
  expect(screen.getByText(/Couldn’t start wallet signing/)).toBeVisible();
  expect(open).toHaveBeenCalledTimes(1);
});

it("rejects a reply after the signed expiry even if the app timer has not fired", async () => {
  const now = Date.now();
  const clock = jest.spyOn(Date, "now").mockReturnValue(now);
  send.mockResolvedValueOnce(makeChallenge(now));
  scene();
  await press("Link test wallet");
  await waitFor(() => expect(open).toHaveBeenCalledTimes(1));
  await reply(selected(first));
  clock.mockReturnValue(now + 300_000);
  await reply(signed(first));
  expect(screen.getByText(/wallet request expired/)).toBeVisible();
  expect(send).toHaveBeenCalledTimes(1);
});

it("prompts for a recent sign-in on an unauthorized challenge", async () => {
  send.mockRejectedValueOnce(new AuthError(403));
  scene();
  await press("Link test wallet");
  await waitFor(() => expect(open).toHaveBeenCalledTimes(1));
  await reply(selected(first));
  expect(screen.getByText(/Sign out and sign back in/)).toBeVisible();
});

it("requires explicit confirmation to unlink and then refreshes the masked status", async () => {
  send.mockResolvedValueOnce({ linked: false }).mockResolvedValueOnce({ id: memberId, wallet: null });
  const { onStatusSaved } = scene(masked);
  await press("Unlink test wallet");
  await press("Keep wallet");
  expect(send).not.toHaveBeenCalled();
  await press("Unlink test wallet");
  await press("Confirm unlink");
  expect(await screen.findByText("No wallet linked.")).toBeVisible();
  expect(send).toHaveBeenCalledWith("access", "DELETE", "/wallet");
  expect(onStatusSaved).toHaveBeenCalledWith(null);
});

it("keeps callback secrets out of the router on both warm and cold launches", () => {
  expect(redirectSystemPath({ path: signed(first), initial: true })).toBe("/settings");
  expect(redirectSystemPath({ path: signed(first), initial: false })).toBeNull();
  expect(redirectSystemPath({ path: "sagapps://settings", initial: false })).toBe("sagapps://settings");
});
