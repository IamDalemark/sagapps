import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import * as store from "expo-secure-store";
import Settings from "../../app/settings";
import { beforeUpload, bindCollection, loadMember, withdraw } from "./collection";
import { memberRequest } from "./member";
import { ensureInstallation } from "./installation";
import { useSession } from "./Session";

jest.mock("expo-secure-store", () => ({
  getItemAsync: jest.fn(), setItemAsync: jest.fn(), deleteItemAsync: jest.fn(),
}));
jest.mock("expo-router", () => ({ Link: jest.requireActual("react-native").Text }));
jest.mock("./member");
jest.mock("./Session");
jest.mock("./installation");

const send = jest.mocked(memberRequest);
const off = { manual: false, background: false, probes: false };
const member = { id: "one", enrolled: true, consent: { ...off, revision: 3 } };
const active = { ...member, consent: { ...member.consent, manual: true } };
const token = async () => "access";
const removeSession = jest.fn();
const storage = new Map<string,string>();
const press = async (name: string) => {
  await waitFor(() => expect(screen.getByRole("button", {name})).toBeEnabled());
  fireEvent.press(screen.getByRole("button", {name}));
};
beforeEach(() => {
  storage.clear();
  send.mockReset();
  jest.mocked(store.getItemAsync).mockImplementation(async key => storage.get(key) ?? null);
  jest.mocked(store.setItemAsync).mockImplementation(async (key, val) => { storage.set(key, val); });
  jest.mocked(store.deleteItemAsync).mockImplementation(async key => { storage.delete(key); });
  jest.mocked(useSession).mockReturnValue({
    signedIn: true, busy: false, login: jest.fn(), logout: jest.fn(), accessToken: token, removeSession,
  });
});

it("keeps denied visitors on the map without registration or collection prompts", async () => {
  send.mockResolvedValueOnce({...member, enrolled:false});
  render(<Settings />);
  expect(await screen.findByText("Not enrolled")).toBeVisible();
  expect(screen.getByText(/Coverage map/)).toBeVisible();
  expect(screen.queryByRole("switch")).toBeNull();
  expect(ensureInstallation).not.toHaveBeenCalled();
});

it("submits separate opt-ins with the displayed policy and current revision", async () => {
  send.mockResolvedValueOnce(member).mockResolvedValueOnce({...off, manual:true, background:true, probes:true, revision:4});
  render(<Settings />);
  const manual = await screen.findByRole("switch", {name:"Manual measurements"});
  expect(screen.getByRole("switch",{name:"Background collection"})).toBeDisabled();
  fireEvent(manual, "valueChange", true);
  expect(screen.getByRole("switch",{name:"Automatic speed tests"})).toBeDisabled();
  fireEvent(screen.getByRole("switch",{name:"Background collection"}), "valueChange", true);
  fireEvent(screen.getByRole("switch",{name:"Automatic speed tests"}), "valueChange", true);
  await press("Save choices");
  expect(await screen.findByText("Choices saved.")).toBeVisible();
  expect(ensureInstallation).toHaveBeenCalledWith("one", "access");
  expect(send).toHaveBeenLastCalledWith("access","PUT","/consents", {
    revision:3, manual:true, background:true, probes:true, policy_version:"pilot-v1",
  });
});

it("stops and wipes offline, then syncs withdrawal before any upload or opt-in", async () => {
  const stop = jest.fn();
  const discard = jest.fn();
  const detach = bindCollection({ stop, discard });
  send.mockRejectedValueOnce(new Error("offline"));
  const result = withdraw("one", token);
  expect(stop).toHaveBeenCalled();
  await expect(result).rejects.toThrow();
  expect(discard).toHaveBeenCalled();
  expect(storage.size).toBe(1);
  send.mockResolvedValueOnce(active).mockResolvedValueOnce({...off, revision:4});
  expect(await beforeUpload("one",3,"access")).toBe(false);
  expect(send).toHaveBeenLastCalledWith("access","PUT","/consents", {
    revision:3, ...off, policy_version:"pilot-v1",
  });
  expect(storage.size).toBe(0);
  detach();
});

it("never uses another member’s session to revoke or upload", async () => {
  await expect(withdraw("one",async () => null)).rejects.toThrow();
  send.mockResolvedValue({...active,id:"two"});
  expect(await beforeUpload("one",3,"access")).toBe(false);
  expect(storage.size).toBe(1);
  expect(send).toHaveBeenCalledTimes(1);
});

it("preserves pending withdrawal through a stale policy conflict", async () => {
  send.mockResolvedValueOnce(active).mockRejectedValueOnce(new Error("conflict"));
  await expect(withdraw("one",token)).rejects.toThrow();
  expect(storage.size).toBe(1);
  send.mockResolvedValueOnce(member);
  expect(await loadMember("access")).toEqual(member);
  expect(storage.size).toBe(0);
});

it("requires confirmation before deletion and drops local access on success", async () => {
  send.mockResolvedValueOnce(member).mockResolvedValueOnce(undefined);
  render(<Settings />);
  await press("Delete account");
  expect(send).toHaveBeenCalledTimes(1);
  expect(screen.getByText(/contract roots/i)).toBeVisible();
  await press("Permanently delete account");
  await waitFor(() => expect(removeSession).toHaveBeenCalled());
  expect(send).toHaveBeenLastCalledWith("access","DELETE","",{confirm:true});
});

it("keeps local withdrawal visible when the service is offline and supports retry", async () => {
  send.mockResolvedValueOnce(active).mockRejectedValueOnce(new Error("offline"))
    .mockResolvedValueOnce(active).mockResolvedValueOnce({...off, revision:4});
  render(<Settings />);
  await press("Withdraw consent");
  expect(await screen.findByText(/Collection paused/)).toBeVisible();
  expect(screen.getByRole("button",{ name:"Save choices" })).toBeDisabled();
  await press("Retry withdrawal");
  expect(await screen.findByText(/Collection is off/)).toBeVisible();
});

it("allows only current grants and matching owner revisions through the upload gate", async () => {
  send.mockResolvedValue(active);
  expect(await beforeUpload("one",3,"access")).toBe(true);
  expect(await beforeUpload("one",2,"access")).toBe(false);
  send.mockResolvedValueOnce({...active,enrolled:false});
  expect(await beforeUpload("one",3,"access")).toBe(false);
});
