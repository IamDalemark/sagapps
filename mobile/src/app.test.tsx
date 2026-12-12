import { renderRouter, screen } from "expo-router/testing-library";
import { PermissionsAndroid } from "react-native";
import { fireEvent } from "@testing-library/react-native";
import * as api from "./api";
import Layout from "./app/_layout";
import Guest from "./app/index";

beforeEach(() => {
  jest.spyOn(api, "publicConfig").mockReturnValue(null);
});

it("opens guest browsing without asking for an account or permissions", () => {
  const request = jest.spyOn(PermissionsAndroid, "request");
  const multiple = jest.spyOn(PermissionsAndroid, "requestMultiple");
  renderRouter({ _layout: Layout, index: Guest });
  expect(screen.getByText("Guest")).toBeVisible();
  expect(screen.getByText("Coverage map")).toBeVisible();
  expect(screen.queryByText(/sign in|create account/i)).toBeNull();
  expect(request).not.toHaveBeenCalled();
  expect(multiple).not.toHaveBeenCalled();
});

jest.mock("@rnmapbox/maps", () => ({
  setAccessToken: jest.fn(),
  setTelemetryEnabled: jest.fn(),
  MapView: jest.requireActual("react-native").View,
  Camera: () => null,
}));

it("does not make requests without settings", () => {
  const fetcher = jest.spyOn(global, "fetch");
  renderRouter({ _layout: Layout, index: Guest });
  expect(screen.getByText("Map unavailable")).toBeVisible();
  expect(fetcher).not.toHaveBeenCalled();
});

it("recovers from a service outage before opening the map", async () => {
  const maps = jest.requireMock("@rnmapbox/maps");
  jest.mocked(api.publicConfig).mockReturnValue({
    origin: "https://service.example", publicToken: "pk.example.signature",
  });
  jest.spyOn(global, "fetch").mockRejectedValueOnce(new Error("offline"))
    .mockResolvedValue(new Response('{"status":"ok"}'));
  maps.setAccessToken.mockResolvedValue("pk.example.signature");
  renderRouter({ _layout: Layout, index: Guest });
  fireEvent.press(await screen.findByText("Try again"));
  expect(await screen.findByTestId("basemap")).toBeVisible();
  expect(maps.setTelemetryEnabled).toHaveBeenCalledWith(false);
  fireEvent(screen.getByTestId("basemap"), "mapLoadingError");
  expect(screen.getByText("Map unavailable")).toBeVisible();
});

it("contains native initialization errors without disclosing details", async () => {
  jest.mocked(api.publicConfig).mockReturnValue({
    origin: "https://service.example", publicToken: "pk.example.signature",
  });
  jest.spyOn(global, "fetch").mockResolvedValue(new Response('{"status":"ok"}'));
  jest.requireMock("@rnmapbox/maps").setAccessToken.mockRejectedValue(new Error("sensitive"));
  renderRouter({ _layout: Layout, index: Guest });
  expect(await screen.findByText("Try again")).toBeVisible();
  expect(screen.queryByText(/sensitive/)).toBeNull();
  expect(screen.queryByTestId("basemap")).toBeNull();
});
