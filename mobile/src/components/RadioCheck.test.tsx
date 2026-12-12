import { fireEvent, render, screen } from "@testing-library/react-native";
import { PermissionsAndroid } from "react-native";
import { diagnoseRadio } from "../../modules/radio";
import { RadioCheck } from "./RadioCheck";

jest.mock("../../modules/radio", () => ({ diagnoseRadio: jest.fn() }));

it("reads only on request, never asks for permission and replaces stale results", async () => {
  const request = jest.spyOn(PermissionsAndroid, "request");
  const multiple = jest.spyOn(PermissionsAndroid, "requestMultiple");
  jest.mocked(diagnoseRadio)
    .mockResolvedValueOnce({ state: "available", route: "cellular", radio: "LTE", signalDbm: -91 })
    .mockResolvedValueOnce({ state: "unavailable" });
  render(<RadioCheck />);
  expect(diagnoseRadio).not.toHaveBeenCalled();
  fireEvent.press(screen.getByText("Check radio"));
  expect(await screen.findByText("Signal available · cellular · LTE · -91 dBm")).toBeVisible();
  fireEvent.press(screen.getByText("Check radio"));
  expect(await screen.findByText("Radio unavailable")).toBeVisible();
  expect(screen.queryByText(/dBm/)).toBeNull();
  expect(request).not.toHaveBeenCalled();
  expect(multiple).not.toHaveBeenCalled();
});
