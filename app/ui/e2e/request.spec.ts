import { expect, type Page, test } from "@playwright/test";

/** Requests to a made-up daemon: nothing goes over the network. */
interface Req {
  id: string;
  name: string;
  group: string;
  method: string;
  url: string;
  auth: { kind: string; secret: string };
  [k: string]: unknown;
}
class Client {
  kept: Req[] = [];
  sent: { id: string; at_ms: number; request: Req; to: string; status: number; ms: number }[] = [];
  asked: { request: Req; base: string; from: string }[] = [];
  answer(command: string, p: Record<string, never>): unknown {
    const hide = (r: Req) => ({
      ...r,
      auth: { ...r.auth, secret: r.auth.secret ? "(kept)" : "" },
    });
    switch (command) {
      case "run.profile.list":
        return { profiles: [{ run: "r1", name: "shop", kind: "java", root: "/pretend/shop" }] };
      case "run.list":
        return {
          runs: [
            { run: "r1", name: "shop", state: "running", status: "running", ports: { http: 18080 } },
          ],
        };
      case "requests.list":
        return { kept: this.kept, envs: [], sent: this.sent };
      case "requests.save": {
        const r = hide((p as unknown as { request: Req }).request);
        r.id ||= `k${this.kept.length + 1}`;
        this.kept = [...this.kept.filter((k) => k.id !== r.id), r];
        return { request: r };
      }
      case "requests.send": {
        const q = p as unknown as { request: Req; base: string; from: string };
        this.asked.push(q);
        const id = `s${this.asked.length}`;
        const to = q.base + q.request.url;
        this.sent.unshift({ id, at_ms: Date.now(), request: hide(q.request), to, status: 200, ms: 5 });
        const list = Array.from({ length: 2000 }, (_, i) => `{"id":1234567890123456${1000 + i}}`);
        const body = `{"list":[${list.join(",")}]}`;
        return {
          status: 200,
          reason: "OK",
          headers: [["content-type", "application/json"]],
          body,
          binary: false,
          cut: false,
          bytes: body.length,
          ms: 5,
          sent: id,
        };
      }
      default:
        return null;
    }
  }
}

async function openWith(page: Page, client: Client) {
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const result = client.answer(command, m.params?.params ?? {});
      const reply =
        result !== null
          ? { result }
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
    openFolder("/pretend/shop");
    openView("request", { singleton: true, where: "bottom" });
  });
  await expect(page.getByLabel("Address", { exact: true })).toBeVisible();
}
const copied = (page: Page) =>
  page.evaluate(() => (window as unknown as { copied: string }).copied ?? "");

test("a long answer scrolls by itself, is laid out and copied", async ({ page }) => {
  const client = new Client();
  await openWith(page, client);
  const url = page.getByLabel("Address", { exact: true });
  await url.fill("/orders?page=2");
  await url.press("Enter");
  await expect(page.locator(".req-status")).toHaveText("200 OK");
  expect(client.asked[0]).toMatchObject({ base: "http://localhost:18080" });
  const scroller = page.locator(".req-answer .cm-scroller");
  const [all, seen] = await scroller.evaluate((e) => [e.scrollHeight, e.clientHeight]);
  expect(all).toBeGreaterThan((seen ?? 0) * 5);
  expect(seen).toBeLessThan(600);
  await scroller.hover();
  await page.mouse.wheel(0, 1_000_000);
  await expect(page.locator(".req-answer .cm-content")).toContainText("12345678901234562999");
  await page.getByLabel("Copy what is shown").click();
  expect(await copied(page)).toContain('\n      "id": 12345678901234561000\n');
});

test("a request is saved in a group and found again, without its token", async ({ page }) => {
  const client = new Client();
  await openWith(page, client);
  const url = page.getByLabel("Address", { exact: true });
  await url.evaluate((el) => {
    const d = new DataTransfer();
    d.setData("text", "curl -X PUT http://localhost:18080/pay/7 -H 'Authorization: Bearer abc'");
    el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true }));
  });
  // The application that has the port, and the token in its own place.
  await expect(url).toHaveValue("/pay/7");
  await expect(page.getByRole("tab", { name: "Bearer token" })).toBeVisible();
  await url.press("ControlOrMeta+s");
  await page.getByLabel("Name", { exact: true }).fill("Pay");
  await page.getByLabel("Group", { exact: true }).fill("Orders");
  await page.keyboard.press("Enter");
  const rows = page.locator(".req-rows");
  await expect(rows.getByRole("button", { name: /Orders/ })).toBeVisible();
  await expect(rows.getByRole("button", { name: /PUT\s*Pay/ })).toBeVisible();
  await expect(rows).not.toContainText("Not saved");

  await url.fill("/pay/8");
  await expect(rows).toContainText("changed");
  await url.press("ControlOrMeta+Enter");
  await expect(page.locator(".req-status")).toBeVisible();
  expect(client.asked[0]).toMatchObject({
    from: "k1",
    request: { method: "PUT", url: "/pay/8", auth: { secret: "(kept)" } },
  });
  await page.getByLabel("Find a request").fill("nothing like it");
  await expect(rows.getByRole("button")).toHaveCount(0);
});
