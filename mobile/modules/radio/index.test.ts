import { requireOptionalNativeModule } from "expo";
import { diagnoseRadio } from "./index";

jest.mock("expo", () => ({ requireOptionalNativeModule: jest.fn() }));

const load = jest.mocked(requireOptionalNativeModule);

test("an absent or denied radio is unavailable", async () => {
  load.mockReturnValueOnce(null);
  await expect(diagnoseRadio()).resolves.toEqual({ state: "unavailable" });
  load.mockReturnValueOnce({ diagnose: async () => { throw new Error("denied"); } });
  await expect(diagnoseRadio()).resolves.toEqual({ state: "unavailable" });
});

test("explicit diagnosis reads the registered adapter once", async () => {
  const diagnose = jest.fn().mockResolvedValue({ state: "data_disabled" });
  load.mockReturnValueOnce({ diagnose });
  await expect(diagnoseRadio()).resolves.toEqual({ state: "data_disabled" });
  expect(load).toHaveBeenCalledWith("SagappsRadio");
  expect(diagnose).toHaveBeenCalledTimes(1);
});
