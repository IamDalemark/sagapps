import vectors from "../../fixtures/boundaries.json";
import { observationDigest, pilotCell, manilaWeek } from "./boundaries";

it.each(vectors.h3)("converts ($lat, $lng) to the shared cell and parent", ({ lat, lng, cell, parent }) => {
  expect(pilotCell(lat, lng)).toEqual({ cell, parent });
});

it.each(vectors.weeks)("assigns $utc to Manila week $week", ({ utc, week }) => {
  expect(manilaWeek(new Date(utc))).toBe(week);
});

it.each(vectors.digests)("preserves null fields and leading zeros in $keccak256", ({ payload, canonical, keccak256 }) => {
  expect(observationDigest(payload)).toEqual({ canonical, keccak256 });
});

it.each([[91, 0], [0, -181], [NaN, 0]])("rejects invalid coordinates", (lat, lng) => {
  expect(() => pilotCell(lat, lng)).toThrow(RangeError);
});

it.each([NaN, Infinity, 0.5, Number.MAX_SAFE_INTEGER + 1, undefined, "\uD800"])(
  "rejects invalid observation values", value => {
    expect(() => observationDigest({ value })).toThrow(TypeError);
  },
);

it("leaves the Expo UTF-8 decoder available to other modules", () => {
  expect(new TextDecoder().decode(new Uint8Array([0x53, 0x47, 0x50]))).toBe("SGP");
});
