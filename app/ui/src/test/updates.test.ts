import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { history } from "../core/notify";
import {
  getUpdate,
  lookForUpdate,
  newer,
  putUpdate,
  sayLook,
  setNewer,
  setStep,
  setUpdateOpen,
  step,
  updateOpen,
} from "../core/updates";
import { atWork } from "../views/update";
import { isVersion } from "../views/updateRows";

vi.mock("../core/rpc", async (real) => ({ ...(await real<object>()), call: async () => ({}) }));

const ears: Record<string, (e: { payload: unknown }) => void> = {};
const invoke = vi.fn();
const found = { state: "new", version: "1.1.0", notes: "", size: 9, stuck: null, page: "" };

beforeEach(() => {
  (window as { __TAURI__?: unknown }).__TAURI__ = {
    core: { invoke },
    event: {
      listen: async (name: string, cb: (e: { payload: unknown }) => void) => {
        ears[name] = cb;
        return () => delete ears[name];
      },
    },
  };
});
afterEach(() => {
  delete (window as { __TAURI__?: unknown }).__TAURI__;
  invoke.mockReset();
  setNewer(null);
  setStep({ at: "found" });
  setUpdateOpen(false);
});

describe("a newer version", () => {
  it("is found in silence and shown when asked", async () => {
    invoke.mockResolvedValue(found);
    await lookForUpdate();
    expect([newer()?.version, updateOpen()]).toEqual(["1.1.0", false]);
    await lookForUpdate(true);
    expect(updateOpen()).toBe(true);
    expect(invoke).toHaveBeenLastCalledWith("update_look", { asked: true });
  });
  it("is not missed by a word when nobody asked", async () => {
    const before = history().length;
    invoke.mockRejectedValue("The server cannot be reached.");
    await lookForUpdate();
    expect(history().length).toBe(before);
    await lookForUpdate(true);
    expect(history()[0]?.text).toBe("The server cannot be reached.");
  });
  it("is got, told how far, and put in place", async () => {
    setNewer({ ...found });
    invoke.mockImplementation(async (c: string) => {
      if (c === "update_get") {
        ears["update-progress"]?.({ payload: { got: 4, all: null } });
        expect(step()).toEqual({ at: "gets", got: 4, all: 9 });
        // A look in between changes nothing.
        await lookForUpdate();
      }
    });
    expect(await getUpdate()).toBe(true);
    expect(step().at).toBe("ready");
    expect(invoke.mock.calls.map((c) => c[0])).toEqual(["update_get"]);
    await putUpdate();
    expect(step().at).toBe("puts");
    ears["update-failed"]?.({ payload: "Not signed by us." });
    expect(step()).toEqual({ at: "failed", why: "Not signed by us.", ready: true });
    expect(updateOpen()).toBe(true);
  });
  it("says why it was not got", async () => {
    setNewer({ ...found });
    invoke.mockRejectedValue("Cut off.");
    expect(await getUpdate()).toBe(false);
    expect(step()).toEqual({ at: "failed", why: "Cut off.", ready: false });
  });
});

describe("words of an update", () => {
  it("says what the restart ends", () => {
    expect(atWork(0, 0, 0)).toBe("");
    expect(atWork(1, 2, 0)).toBe("The restart stops 1 agent at work and 2 running applications.");
    expect(atWork(0, 0, 1)).toBe("1 file is not saved yet.");
  });
  it("says what a look gave", () => {
    expect(sayLook({ state: "current" })).toBe("This is the newest version.");
    expect(sayLook({ state: "held", version: "2.0.0" })).toContain("2.0.0");
  });
  it("knows a version", () => {
    expect(["1.2.0", "1.2.0-beta.3", "1.2", "v1.2.0", "new"].map(isVersion)).toEqual([
      ...[true, true, false, false, false],
    ]);
  });
});
