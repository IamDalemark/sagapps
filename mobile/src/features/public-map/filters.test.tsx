import { fireEvent, render, screen, waitFor, within } from "@testing-library/react-native";
import * as Location from "expo-location";
import * as api from "../../api";
import Guest from "../../app/index";

jest.mock("@rnmapbox/maps", () => ({
  setAccessToken: jest.fn(),
  setTelemetryEnabled: jest.fn(),
  MapView: jest.requireActual("react-native").View,
  Camera: () => null,
}));
jest.mock("expo-location", () => ({ requestForegroundPermissionsAsync: jest.fn() }));
jest.mock("../../features/identity/Session", () => ({ useSession: () => ({ signedIn: false }) }));
jest.mock("../../components/RadioCheck", () => ({ RadioCheck: () => null }));

const cell = "886875202bfffff";
const primary = { area: "876875202ffffff", label: "Iloilo pilot", center: [10.7, 122.55], cells: [cell] } as const;
const weeks = ["2026-12-07", "2026-11-30"];
const releases = weeks.map(week => ({ week, id: week, generated_at: "2026-12-12T00:00:00Z" }));

test("local search and comparison carry the selected period, band, context and signal type", async () => {
  jest.spyOn(api, "publicConfig").mockReturnValue(null);
  jest.spyOn(api, "mapCatalog").mockResolvedValue({
    areas: [
      { ...primary, center: [...primary.center], cells: [...primary.cells] },
      { area: "876875200ffffff", center: [10.71, 122.54], cells: [], label: "Jaro pilot" },
    ],
    latest_week: weeks[0]!, carriers: ["Globe", "Smart"], releases,
  });
  const query = jest.spyOn(api, "mapCells").mockImplementation(async filters => ({
    cells: [{ cell, selected: filters.carrier === "Smart" && filters.context === "indoor"
      ? { value: null, count: 4, unit: "dBm", evidence: "insufficient_data", status: null }
      : { value: filters.carrier === "Smart" ? -104 : -99, count: 7, unit: "dBm", evidence: "limited_evidence", status: null } }],
    release: releases.find(release => release.week === filters.week)!,
    unit: "dBm", method: "visible-slices-v1", limitations: [], week: filters.week,
  }));
  render(<Guest />);
  const search = await screen.findByLabelText("Search by city or area");
  fireEvent.changeText(search, "JARO");
  expect(screen.getByText("Jaro pilot")).toBeVisible();
  expect(screen.queryByText("Iloilo pilot")).toBeNull();
  fireEvent.press(screen.getByRole("button", { name: "Jaro pilot" }));
  await waitFor(() => expect(query.mock.lastCall?.[0].area).toBe("876875200ffffff"));
  fireEvent.changeText(search, "iloilo");
  fireEvent.press(screen.getByRole("button", { name: "Iloilo pilot" }));

  fireEvent.press(screen.getByText("Week · 2026-12-07"));
  fireEvent.press(screen.getByRole("button", { name: "2026-11-30" }));
  fireEvent.press(screen.getByText("Time band (Manila) · All bands"));
  fireEvent.press(screen.getByRole("button", { name: "12:00–18:00" }));
  fireEvent.press(screen.getByText("Metric · Service failures (%)"));
  fireEvent.press(screen.getByRole("button", { name: "NR SS-RSRP (dBm)" }));
  expect(screen.getByText("Globe · Week of 2026-11-30 · NR SS-RSRP (dBm)")).toBeVisible();

  fireEvent.press(await screen.findByRole("button", { name: "Cell 1 · -99 dBm" }));
  const heading = screen.getByRole("header", { name: "Iloilo pilot · Cell 1" });
  expect(heading).toBeVisible();
  fireEvent.press(screen.getByText("Compare carrier · Off"));
  fireEvent.press(screen.getByRole("button", { name: "Smart" }));
  expect(await screen.findByText("-104 dBm")).toBeVisible();
  expect(query.mock.lastCall?.[0]).toEqual({
    area: primary.area, week: "2026-11-30", carrier: "Smart", band: "2", metric: "nr_ss_rsrp",
  });

  fireEvent.press(screen.getByText("Context · All contexts"));
  fireEvent.press(screen.getByRole("button", { name: "Indoor" }));
  expect(await screen.findByText("Comparable evidence is unavailable for this cell and filter.")).toBeVisible();
  expect(query.mock.lastCall?.[0].context).toBe("indoor");
  expect(screen.queryByText("4 observations across slices")).toBeNull();
  expect(screen.queryByText("-104 dBm")).toBeNull();
  expect(within(screen.getByLabelText("Map legend")).getByText(/NR SS-RSRP/)).toBeVisible();
  expect(Location.requestForegroundPermissionsAsync).not.toHaveBeenCalled();
});


test("the guest screen asks for foreground permission only after Locate me is pressed", async () => {
  jest.spyOn(api, "publicConfig").mockReturnValue({
    origin: "https://service.example", publicToken: "pk.example.signature",
  });
  jest.spyOn(api, "checkService").mockResolvedValue(true);
  jest.spyOn(api, "mapCatalog").mockResolvedValue({
    areas: [], carriers: [], latest_week: null, releases: [],
  });
  jest.mocked(Location.requestForegroundPermissionsAsync).mockResolvedValue({
    status: "denied", granted: false, canAskAgain: true, expires: "never",
  } as Location.LocationPermissionResponse);
  render(<Guest />);
  const locate = await screen.findByRole("button", { name: "Locate me" });
  expect(Location.requestForegroundPermissionsAsync).not.toHaveBeenCalled();
  fireEvent.press(locate);
  expect(await screen.findByText(/Location access was declined/)).toBeVisible();
  expect(Location.requestForegroundPermissionsAsync).toHaveBeenCalledTimes(1);
  expect(screen.getByTestId("basemap")).toBeVisible();
});
