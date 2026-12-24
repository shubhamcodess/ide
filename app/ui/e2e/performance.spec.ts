import { expect, type Page, test } from "@playwright/test";

/** An application that is made up: nothing here starts a process. */
const FILE = "/pretend/shop/Orders.java";
const TEXT = "class Orders {\n  void take() {\n    price();\n  }\n}\n";
const SNAP = {
  id: 1,
  version: 1,
  language: "java",
  tokens: [],
  issues: [],
  outline: [],
  folding: [],
  disk_version: "1",
};
const call = (at: string, total: number, calls: object[] = [], own = 0) => {
  const [cls, method] = at.split("#");
  return {
    class: `com.corp.${cls}`,
    method,
    line: 3,
    own,
    total,
    calls,
    ...(cls === "Orders" ? { source: FILE } : {}),
  };
};
const PROFILE = {
  samples: 100,
  facts: {
    seconds: 9,
    cpu: 40,
    cpu_most: 90,
    collections: 0,
    pauses_ms: 0,
    longest_pause_ms: 0,
    heap_most: 1e6,
    exceptions: 0,
  },
  threads: { "exec-*": 100 },
  hot: [
    { ...call("Orders#take", 80), own: 5 },
    { ...call("Driver#read", 75), own: 75 },
  ],
  calls: [
    call("Server#run", 100, [
      call("Proxy#call", 80, [call("Orders#take", 80, [call("Driver#read", 75, [], 75)], 5)]),
      call("Other#idle", 20, [], 20),
    ]),
  ],
  waits: [
    {
      kind: "network",
      what: "db:5432",
      count: 12,
      ms: 2400,
      longest_ms: 900,
      by: { class: "com.corp.Orders", method: "take", line: 3, source: FILE },
      through: "org.postgresql.Driver",
    },
  ],
  allocated: [],
  lines: { [FILE]: [{ line: 3, samples: 80, wait_ms: 2400 }] },
};

class App {
  recording: number | null = null;
  heaps = 0;
  asked: string[] = [];
  answer(command: string): unknown {
    this.asked.push(command);
    switch (command) {
      case "run.profile.list":
        return { profiles: [{ run: "r1", name: "shop", kind: "java", root: "/pretend/shop" }] };
      case "run.list":
        return {
          runs: [
            {
              run: "r1",
              name: "shop",
              state: "running",
              status: "running",
              pid: 7,
              ports: {},
              recording_ms: this.recording,
            },
          ],
        };
      case "run.record.start":
        this.recording = 0;
        return {};
      case "run.record.discard":
        this.recording = null;
        return {};
      case "run.record.stop":
        this.recording = null;
        return { file: "/pretend/shop-1.jfr", root: "/pretend/shop", profile: PROFILE };
      case "run.threads":
        return {
          deadlock: false,
          threads: [1, 2, 3].map((n) => ({
            name: `exec-${n}`,
            state: "WAITING",
            daemon: true,
            cpu_ms: n,
            frames: [{ class: "a.Queue", method: "take", file: "Queue.java", line: 9 }],
          })),
        };
      case "run.heap": {
        const n = ++this.heaps * 1000;
        return {
          count: n,
          bytes: n * 24,
          classes: [
            { class: "java.lang.String", count: 9000, bytes: 216_000 },
            { class: "com.corp.Order", count: n, bytes: n * 24 },
          ],
        };
      }
      case "run.recordings":
        return {
          kept: [{ file: "/pretend/shop-1.jfr", name: "shop", at_ms: 1, bytes: 4096, heap: false }],
        };
      default:
        return null;
    }
  }
}

async function openWith(page: Page, app: App) {
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const reply = command.startsWith("run.")
        ? { result: app.answer(command) }
        : /^(session|events)\./.test(command)
          ? { result: {} }
          : command === "file.read"
            ? { result: { text: TEXT, binary: false, version: "1", size: TEXT.length } }
            : command === "doc.open"
              ? { result: { ...SNAP, ...m.params.params } }
              : { error: { code: -32000, message: "not in this test" } };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const { openFolder, openView } = await import("/src/core/layout.ts" as string);
    openFolder("/pretend/shop");
    openView("editor", { props: { root: "/pretend/shop", path: "Orders.java" }, where: "main" });
    openView("performance", { singleton: true, where: "bottom" });
  });
}
const view = (page: Page) => page.locator(".perf-view");
const button = (page: Page, name: string | RegExp) => view(page).getByRole("button", { name });
/** Pictures to look at, only when asked for. */
const picture = async (page: Page, name: string) => {
  const to = process.env.PICTURES;
  if (to) await page.screenshot({ path: `${to}/${name}.png` });
};

test("a recording shows one's own code, with numbers in it", async ({ page }) => {
  const app = new App();
  await openWith(page, app);
  await button(page, "Record").click();
  await button(page, /Stop and show/).click();
  const blocks = page.locator(".perf-block");
  await expect(blocks).toHaveText(["Orders.take", "Driver.read"]);
  await expect(page.locator(".perf-facts")).toContainText("shop: 9.0 s · processor 40%");
  await expect(page.locator(".cm-hot")).toHaveAttribute("data-text", "80% · waited 2.4 s");
  await picture(page, "flame");
  await button(page, "Only my code").click();
  await expect(blocks).toHaveCount(5);
  // The arrows walk, Enter fills the width, Escape goes back.
  await page.locator(".perf-flame").focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect(page.locator(".perf-said")).toContainText("Proxy.call");
  await page.keyboard.press("Enter");
  await expect(button(page, "Whole graph")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(button(page, "Whole graph")).toBeHidden();
  await button(page, "Waits").click();
  await expect(page.locator(".perf-row")).toContainText("answer from db:5432");
  await button(page, "Numbers in the code").click();
  await expect(page.locator(".cm-hot")).toHaveCount(0);
});

test("a recording can be thrown away", async ({ page }) => {
  const app = new App();
  await openWith(page, app);
  await button(page, "Record").click();
  await button(page, "Throw the recording away").click();
  await expect(button(page, "Record")).toBeVisible();
  expect(app.asked).toContain("run.record.discard");
  expect(app.asked).not.toContain("run.record.stop");
});

test("threads that do the same are one, and memory says what grew", async ({ page }) => {
  await openWith(page, new App());
  await button(page, "Threads").click();
  await expect(page.locator(".perf-thread")).toHaveCount(1);
  await expect(page.locator(".perf-thread")).toContainText("exec × 3");
  await button(page, "Memory").click();
  await button(page, "Count the objects").click();
  await button(page, "Count again").click();
  const first = page.locator(".perf-row").first();
  await expect(first).toContainText("com.corp.Order");
  await expect(first).toContainText("+24 KB");
  await picture(page, "heap");
  await button(page, "Kept").click();
  await expect(page.locator(".perf-kept")).toHaveText("shop");
});
