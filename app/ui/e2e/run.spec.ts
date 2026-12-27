import { readFileSync } from "node:fs";
import { expect, type Page, test } from "@playwright/test";

/** An application that is made up: nothing here starts a process. */
const LINES = Array.from({ length: 400 }, (_, i) => ({
  n: i + 1,
  at_ms: 1_000_000_000_000 + i * 2000,
  text: i === 9 ? "ERROR no tea" : `order ${i + 1} is paid`,
  level: i === 9 ? "ERROR" : "INFO",
}));

async function openWith(
  page: Page,
  answers: boolean,
  asked: string[] = [],
  more: Record<string, unknown> = {},
) {
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? {};
      asked.push(command);
      const known: Record<string, unknown> = {
        "run.profile.list": {
          profiles: [{ run: "r1", name: "shop", kind: "java", root: "/pretend/shop" }],
        },
        "run.list": {
          runs: [
            {
              run: "r1",
              name: "shop",
              state: "running",
              status: "running",
              started_ms: 1_000_000_000_000,
              ports: { http: 18080 },
            },
          ],
        },
        "run.logs": {
          status: "running",
          last: LINES.length,
          lines: LINES.filter((l) => l.n > (p.after ?? 0)),
        },
        "run.address": {
          addresses: [{ ip: "192.168.1.7", name: "en0", vpn: false, answers }],
        },
        ...more,
      };
      const reply =
        command in known
          ? { result: known[command] }
          : /^(session|events)\./.test(command)
            ? { result: {} }
            : { error: { code: -32000, message: "not in this test" } };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const w = window as unknown as { copied: string };
    navigator.clipboard.writeText = async (t: string) => {
      w.copied = t;
    };
    const { openFolder, openView } = await import("/src/core/layout.ts" as string);
    const { setShownRun } = await import("/src/core/running.ts" as string);
    openFolder("/pretend/shop");
    setShownRun("r1");
    openView("run", { singleton: true, where: "bottom" });
  });
  if (!more["run.list"])
    await expect(page.locator(".run-out")).toContainText("order 400 is paid");
}
const copied = (page: Page) =>
  page.evaluate(() => (window as unknown as { copied: string }).copied ?? "");
const choose = (page: Page, name: RegExp) => page.getByRole("menuitem", { name }).first().click();

test("the address is copied for others, or it says why they cannot use it", async ({ page }) => {
  await openWith(page, true);
  await page.locator(".run-address").click();
  await choose(page, /^Copy link for the network/);
  expect(await copied(page)).toBe("http://192.168.1.7:18080");
  await page.locator(".run-address").click();
  await choose(page, /^Send a request/);
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeVisible();
});

test("an application that only this computer hears is not shared", async ({ page }) => {
  await openWith(page, false);
  await page.locator(".run-address").click();
  await expect(page.getByRole("menuitem", { name: /^Copy link for the network/ })).toBeDisabled();
  await expect(page.getByRole("menuitem", { name: /^Open in the browser/ })).toBeEnabled();
});

test("lines are chosen beyond what is on screen, copied and saved", async ({ page }) => {
  await openWith(page, true);
  const out = page.locator(".run-out");
  await out.hover();
  await page.mouse.wheel(0, -100_000);
  await expect(page.locator(".run-line").first()).toHaveText("order 1 is paid");
  const box = await out.boundingBox();
  if (!box) throw new Error("no output");
  await page.mouse.move(box.x + 40, box.y + 12);
  await page.mouse.down();
  await page.mouse.move(box.x + 60, box.y + box.height + 80, { steps: 5 });
  // It goes on by itself, however fast this computer is.
  await expect(out).toContainText(/order (9\d|[1-4]\d\d) is paid/);
  await page.mouse.up();
  await page.keyboard.press("ControlOrMeta+c");
  const lines = (await copied(page)).split("\n");
  expect(lines[0]).toBe("order 1 is paid");
  expect(lines[9]).toBe("ERROR no tea");
  expect(lines.length).toBeGreaterThan(80);

  // Shift takes all up to there.
  await out.click({ position: { x: 40, y: 12 } });
  await out.click({ position: { x: 40, y: 12 + 3 * 18 }, modifiers: ["Shift"] });
  await expect(page.locator(".run-line.picked")).toHaveCount(4);
  await page.keyboard.press("Escape");
  await expect(page.locator(".run-line.picked")).toHaveCount(0);

  const file = page.waitForEvent("download");
  await page.getByRole("button", { name: "Copy or save the output" }).click();
  await page.getByRole("menuitem", { name: /^Everything/ }).last().click();
  const saved = await file;
  expect(saved.suggestedFilename()).toMatch(/^shop \d{4}-\d\d-\d\d \d\d\.\d\d\.\d\d\.log$/);
  expect(readFileSync(await saved.path(), "utf8").trimEnd().split("\n")).toHaveLength(400);
});

test("what was started in a terminal runs here as well, and is stopped", async ({ page }) => {
  const asked: string[] = [];
  const more: Record<string, unknown> = {
    "run.list": { runs: [] },
    "terminal.list": {
      terminals: [{ id: 4, pid: 40, title: "shop", cwd: "/pretend/shop", busy: true }],
    },
    "run.outside": {
      outside: [
        {
          ...{ pid: 41, name: "shop.App", root: "/pretend/shop", module: null, up_ms: 5000 },
          ...{ ports: [18081], above: [40, 1], run: "r1" },
        },
      ],
    },
    "run.outside.stop": { stopped: true },
  };
  await openWith(page, true, asked, more);
  const run = page.locator(".run-view");
  await expect(run.getByText("It was started in a terminal")).toBeVisible({ timeout: 10_000 });
  await expect(run.locator(".run-address")).toHaveText("localhost:18081");
  // No output of a start before passes for its own.
  await expect(page.locator(".run-out")).toBeHidden();
  await run.getByRole("button", { name: "Show the terminal" }).click();
  await expect(page.getByRole("tab", { name: /^shop/ })).toBeVisible();
  await page.getByRole("button", { name: "Run and test" }).click();
  more["run.outside"] = { outside: [] };
  await run.getByRole("button", { name: "Stop", exact: true }).click();
  await expect(run.locator(".run-address")).toHaveCount(0);
  expect(asked).toContain("run.outside.stop");
  expect(asked).not.toContain("run.stop");
});
