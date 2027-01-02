import { expect, test } from "@playwright/test";

test.use({ actionTimeout: 2500 });
type P = Record<string, unknown>;
const NEW = {
  ...{ state: "new", version: "1.1.0", notes: "**New**\n\n- Faster start", size: 31_000_000 },
  ...{ stuck: null, page: "" },
};

/** The app in its window, with a shell that answers as said. */
async function open(page: import("@playwright/test").Page, look: P) {
  const asked: string[] = [];
  await page.exposeFunction("said", (c: string) => void asked.push(c));
  await page.addInitScript((look) => {
    localStorage.setItem("ui.started", "1");
    const w = window as unknown as Record<string, unknown>;
    const ears: Record<string, (e: { payload: unknown }) => void> = {};
    w.ears = ears;
    w.__TAURI__ = {
      core: {
        invoke: async (c: string) => {
          if (!c.startsWith("update_")) return null;
          (w.said as (c: string) => void)(c);
          if (c === "update_look") return look;
          if (c === "update_get")
            await new Promise<void>((go, no) => Object.assign(w, { go, no }));
          return null;
        },
      },
      event: {
        listen: async (name: string, cb: (e: { payload: unknown }) => void) => {
          ears[name] = cb;
          return () => {};
        },
      },
      window: { getCurrentWindow: () => new Proxy({}, { get: () => async () => () => {} }) },
    };
  }, look);
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((raw) => {
      const m = JSON.parse(String(raw));
      const command = String(m.params?.command ?? m.method);
      const ok: Record<string, unknown> = {
        "settings.get": { effective: { updates: { mode: "asked" } }, locked: ["updates.channel"] },
        "kernel.info": { name: "x", version: "1.0.0", pid: 1, os: "macos", arch: "aarch64" },
        "kernel.stop": { stopping: true },
      };
      if (command === "kernel.stop") asked.push(command);
      const result = ok[command] ?? (/^(session|events)\./.test(command) ? {} : undefined);
      ws.send(
        JSON.stringify(
          result
            ? { jsonrpc: "2.0", id: m.id, result }
            : { jsonrpc: "2.0", id: m.id, error: { code: -32000, message: "no" } },
        ),
      );
    });
  });
  await page.goto("/");
  await page.getByRole("button", { name: "The app: about, restart and more" }).click();
  await page.getByRole("menuitem", { name: "Check for updates…" }).click();
  return asked;
}
const call = (page: import("@playwright/test").Page, f: string, x?: unknown) =>
  page.evaluate(
    ([f, x]) => {
      const w = window as unknown as Record<string, (v?: unknown) => void> & {
        ears: Record<string, (e: { payload: unknown }) => void>;
      };
      const ear = w.ears[f as string];
      if (ear) ear({ payload: x });
      else w[f as string]?.(x);
    },
    [f, x] as const,
  );

test("one click gets the new version and opens it", async ({ page }) => {
  const asked = await open(page, NEW);
  const box = page.getByRole("dialog", { name: "Update" });
  await expect(box).toContainText("Version 1.1.0");
  await expect(box).toContainText("Faster start");
  await expect(box).toContainText("31 MB");
  await box.getByRole("button", { name: "Update and restart" }).click();
  await call(page, "update-progress", { got: 12_000_000, all: null });
  await expect(box).toContainText("12 MB of 31 MB");
  await expect(page.locator(".st-update")).toHaveText("Downloading");
  await call(page, "go");
  await expect(box).toContainText("Starting the new version");
  await expect.poll(() => asked.at(-1)).toBe("kernel.stop");
  expect(asked).toEqual(["update_look", "update_get", "update_put", "kernel.stop"]);
  await call(page, "update-failed", "The new version is not signed by us.");
  await expect(box).toContainText("not signed by us");
  await expect(box.getByRole("button", { name: "Restart now" })).toBeVisible();
});

test("closed while it loads, it waits for a second click", async ({ page }) => {
  const asked = await open(page, NEW);
  const box = page.getByRole("dialog", { name: "Update" });
  await box.getByRole("button", { name: "Update and restart" }).click();
  await page.keyboard.press("Escape");
  await expect(box).toHaveCount(0);
  await call(page, "go");
  await page.getByRole("button", { name: "Restart to update" }).click();
  expect(asked).not.toContain("update_put");
  await box.getByRole("button", { name: "Restart now" }).click();
  await expect.poll(() => asked.includes("update_put")).toBe(true);
});

test("a cut download can be tried again, and settings of the company are locked", async ({
  page,
}) => {
  await open(page, NEW);
  const box = page.getByRole("dialog", { name: "Update" });
  await box.getByRole("button", { name: "Update and restart" }).click();
  await call(page, "no", "The download was cut off.");
  await expect(box).toContainText("cut off");
  await expect(box.getByRole("button", { name: "Try again" })).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "The app: about, restart and more" }).click();
  await page.getByRole("menuitem", { name: "Settings…" }).click();
  await page.getByRole("button", { name: "Updates", exact: true }).click();
  await expect(page.getByLabel("Look for updates").first()).toContainText("Only when I ask");
  await expect(page.getByLabel("Which versions").first()).toBeDisabled();
});

test("nothing newer is said in words", async ({ page }) => {
  await open(page, { state: "current" });
  await expect(page.locator(".toast")).toContainText("This is the newest version.");
});
