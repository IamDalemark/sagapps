import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import * as api from "../../api";
import Guest from "../../app/index";
import { useSession } from "../identity/Session";
import { offerMarkers } from "./Offers";

jest.mock("@rnmapbox/maps", () => ({
  setAccessToken: jest.fn().mockResolvedValue("pk.example.signature"),
  setTelemetryEnabled: jest.fn(),
  MapView: jest.requireActual("react-native").View,
  Camera: () => null,
  ShapeSource: (props: Record<string, unknown>) =>
    jest.requireActual("react").createElement(
      jest.requireActual("react-native").View,
      { testID: props.id, ...props },
    ),
  Images: () => null,
  FillLayer: () => null,
  LineLayer: () => null,
  SymbolLayer: () => null,
  CircleLayer: () => null,
}));
jest.mock("expo-location", () => ({ requestForegroundPermissionsAsync: jest.fn() }));
jest.mock("../identity/Session", () => ({ useSession: jest.fn() }));
jest.mock("../../components/RadioCheck", () => ({ RadioCheck: () => null }));

const cell = "886875202bfffff";
const areaId = "876875202ffffff";
const area = { area: areaId, label: "Iloilo pilot", center: [10.7, 122.55] as [number, number], cells: [cell] };
const now = Date.UTC(2026, 11, 14, 0, 0, 0);

const activeOffer: api.PublicOffer = {
  id: "offer-active",
  cell,
  area: areaId,
  carrier: "Smart",
  policy_version: "v1",
  bonus_sgp: "2.000000",
  base_sgp: "1.000000",
  eligible_modalities: ["manual", "background"],
  starts_at: "2026-12-13T16:00:00Z", // 2026-12-14 00:00 Manila
  ends_at: "2026-12-20T16:00:00Z",   // 2026-12-21 00:00 Manila
  terms: "Roster frozen at opening (up to 100 enrolled accounts). Normal travel only.",
};

const expiredOffer: api.PublicOffer = {
  ...activeOffer,
  id: "offer-expired",
  ends_at: "2026-12-13T23:59:59Z",
};

beforeEach(() => {
  jest.spyOn(Date, "now").mockReturnValue(now);
  jest.mocked(useSession).mockReturnValue({
    busy: false,
    signedIn: false,
    login: jest.fn(),
    logout: jest.fn(),
    removeSession: jest.fn(),
    accessToken: jest.fn().mockResolvedValue(null),
  });
  jest.spyOn(api, "publicConfig").mockReturnValue({
    origin: "https://service.example",
    publicToken: "pk.example.signature",
  });
  jest.spyOn(api, "checkService").mockResolvedValue(true);
  jest.spyOn(api, "mapCatalog").mockResolvedValue({
    areas: [area],
    carriers: ["Globe", "Smart"],
    latest_week: "2026-12-07",
    releases: [{ id: "rel-1", week: "2026-12-07", generated_at: "2026-12-10T00:00:00Z" }],
  });
  jest.spyOn(api, "mapCells").mockResolvedValue({
    cells: [{
      cell,
      selected: { value: null, count: null, unit: "percent", evidence: "insufficient_data", status: null },
    }],
    week: "2026-12-07",
    unit: "percent",
    method: "visible-slices-v1",
    limitations: [],
    release: { id: "rel-1", week: "2026-12-07", generated_at: "2026-12-10T00:00:00Z" },
  });
});

test("offer markers contain only public H3 coordinates and bonus labels", () => {
  const collection = offerMarkers([activeOffer]);
  expect(collection.features).toHaveLength(1);
  const feature = collection.features[0]!;
  expect(feature.geometry.coordinates[0]).toBeGreaterThan(120);
  expect(feature.properties).toEqual({
    id: "offer-active",
    cell,
    carrier: "Smart",
    label: "+2 test SGP · Smart",
  });
});

test("shows test SGP, carrier, Manila expiry and roster terms without failure claims, prompting login only for personal eligibility or contributing", async () => {
  const offersSpy = jest.spyOn(api, "publicOffers").mockResolvedValue([activeOffer, expiredOffer]);
  render(<Guest />);

  const toggle = await screen.findByRole("switch");
  expect(offersSpy).not.toHaveBeenCalled();
  expect(screen.queryByText(/sign in/i)).toBeNull();

  fireEvent.press(toggle);

  expect(await screen.findByText(/Smart · Cell 1 · \+2 test SGP bonus/)).toBeVisible();
  expect(screen.getByText(/Base \+1 test SGP · Test tokens have no cash value/)).toBeVisible();
  expect(screen.getByText(/Starts 2026-12-14 00:00 Manila \(UTC\+8\)/)).toBeVisible();
  expect(screen.getByText(/Expires 2026-12-21 00:00 Manila \(UTC\+8\)/)).toBeVisible();
  expect(screen.getByText(/Eligible methods: manual, background · Normal travel only/)).toBeVisible();
  expect(screen.getByText(/never prove a service failure/i)).toBeVisible();
  expect(screen.getByText(/Frozen at opening \(up to 100 enrolled accounts\)/)).toBeVisible();
  expect(screen.queryByText("offer-expired")).toBeNull();
  expect(screen.getByTestId("bounty-offers")).toBeTruthy();

  // Viewing public offers still never prompts login.
  expect(screen.queryByText(/sign in/i)).toBeNull();

  // Tapping personal eligibility prompts sign-in.
  fireEvent.press(screen.getByRole("button", { name: "Check my eligibility" }));
  expect(screen.getByText("Sign in to check personal eligibility")).toBeVisible();

  // Tapping contribute measurement prompts sign-in.
  fireEvent.press(screen.getByRole("button", { name: "Contribute measurement" }));
  expect(screen.getByText("Sign in to measure")).toBeVisible();
});

test("signed-in contributor checks personal roster eligibility and sees base-only or bonus status", async () => {
  jest.mocked(useSession).mockReturnValue({
    busy: false,
    signedIn: true,
    login: jest.fn(),
    logout: jest.fn(),
    removeSession: jest.fn(),
    accessToken: jest.fn().mockResolvedValue("token-123"),
  });
  jest.spyOn(api, "publicOffers").mockResolvedValue([activeOffer]);
  const personalSpy = jest.spyOn(api, "personalOfferEligibility").mockResolvedValue({
    offer_id: activeOffer.id,
    eligible_for_bonus: false,
    eligibility: "base_only",
    in_roster: false,
    already_matched: false,
    matched_reading_id: null,
    bonus_sgp: "0.000000",
    offer_bonus_sgp: "2.000000",
    base_sgp: "1.000000",
    policy_version: "v1",
    reason: "not_in_roster",
  });

  render(<Guest />);
  fireEvent.press(await screen.findByRole("switch"));
  expect(await screen.findByText(/Smart · Cell 1 · \+2 test SGP bonus/)).toBeVisible();
  expect(screen.getByText("Contribute measurement")).toBeVisible();

  fireEvent.press(screen.getByRole("button", { name: "Check my eligibility" }));
  await waitFor(() => expect(personalSpy).toHaveBeenCalledWith(activeOffer.id, "token-123", expect.any(AbortSignal)));
  expect(await screen.findByText("Not on this offer’s frozen roster — base 1 test SGP only.")).toBeVisible();
});
