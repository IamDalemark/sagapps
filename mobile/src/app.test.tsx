import { renderRouter, screen } from "expo-router/testing-library";
import { PermissionsAndroid } from "react-native";
import Layout from "./app/_layout";
import Guest from "./app/index";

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
