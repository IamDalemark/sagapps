import { publicConfig, checkService } from "./api";

const origin = "https://service.example";
const publicToken = "pk.example.signature";

it("allows an HTTPS origin and public map token", () => {
  expect(publicConfig(origin + "/", publicToken)).toEqual({ origin, publicToken });
});

it.each([
  undefined, "", "http://service.example", "https://user@service.example",
  origin + "/private", origin + "?key=value", origin + "#secret", origin + ":65536",
])("rejects unsafe service origins", value => {
  expect(publicConfig(value, publicToken)).toBeNull();
});

it.each([undefined, "", "sk.example.signature", "pk.", "pk.a.b c"])(
  "rejects missing or invalid map settings", value => {
    expect(publicConfig(origin, value)).toBeNull();
  },
);

it("requests the public versioned health route without credentials", async () => {
  const fetcher = jest.spyOn(global, "fetch").mockResolvedValue(
    new Response(JSON.stringify({ status: "ok" })),
  );
  expect(await checkService(origin, new AbortController().signal)).toBe(true);
  expect(fetcher).toHaveBeenCalledWith(origin + "/v1/health", {
    credentials: "omit", signal: expect.anything(),
  });
});

it.each([
  new Response('{"status":"ok"}', { status: 503 }),
  new Response('{"status":"unavailable"}'),
  new Response("invalid"),
  new Response("null"),
])("treats unhealthy or malformed responses as unavailable", async response => {
  jest.spyOn(global, "fetch").mockResolvedValue(response);
  expect(await checkService(origin, new AbortController().signal)).toBe(false);
});

it("handles a disconnected service without exposing request details", async () => {
  jest.spyOn(global, "fetch").mockRejectedValue(new Error("Unavailable"));
  expect(await checkService(origin, new AbortController().signal)).toBe(false);
});
