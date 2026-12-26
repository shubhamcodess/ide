import { expect, type Page, test } from "@playwright/test";

/** A cluster that is made up: nothing here runs kubectl or reaches a real one. */
type P = Record<string, unknown>;
const at = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString();
const connection = (name: string, more: object = {}) => ({
  name,
  context: name,
  production: false,
  kept: "abc",
  server: "https://a.example.com",
  sign_in: "token",
  usual_namespace: "shop",
  missing: false,
  ...more,
});
const pod = (name: string, of: string, container: object) => ({
  id: name,
  name,
  namespace: "shop",
  created: at(5),
  phase: "Running",
  owner: { kind: "Deployment", name: of },
  containers: [
    { name: "app", image: `example.com/${of}:1.2`, ports: [{ port: 8080, name: "http" }], ...container },
  ],
});
const work = (name: string, ready: number) => ({
  kind: "Deployment",
  name,
  namespace: "shop",
  created: at(90),
  want: 1,
  ready,
  selector: `app=${name}`,
  images: [`example.com/${name}:1.2`],
});
const CONTEXTS = [
  { name: "shop-test", cluster: "a", server: "https://a.example.com", namespace: "shop", sign_in: "token", insecure: false, current: true },
  {
    name: "arn:aws:eks:eu-1:123456789012:cluster/shop-prod",
    cluster: "b",
    server: "https://b.example.com",
    sign_in: "command",
    command: "aws eks get-token --cluster-name shop-prod",
    insecure: false,
    current: false,
  },
];

class Daemon {
  connections: object[] = [];
  forwards: object[] = [];
  asked: [string, P][] = [];
  rev = 0;
  told = 0;
  of = (command: string) => this.asked.filter(([c]) => c === command).map(([, p]) => p);
  async answer(command: string, p: P): Promise<object> {
    this.asked.push([command, p]);
    switch (command) {
      case "kube.tool":
        return { path: "/usr/bin/kubectl", version: "v1.31.0" };
      case "kube.list":
        return { connections: this.connections };
      case "kube.look":
        if (p.command) return { pending: "new-1", contexts: CONTEXTS, secret: false };
        return { usual: true, files: [], contexts: [] };
      case "kube.save": {
        const c = p.connection as { name: string };
        this.connections.push(connection(c.name, c));
        return { saved: c.name };
      }
      case "kube.test":
        throw new Error("error: You must be logged in to the server (Unauthorized)");
      case "kube.namespaces":
        return { namespaces: ["other", "shop"] };
      case "kube.overview":
        if (p.rev) {
          await new Promise((r) => setTimeout(r, 300));
          return { rev: p.rev, same: true };
        }
        return {
          rev: ++this.rev,
          pods: [
            pod("api-1", "api", { state: "runs", ready: true, since: at(5) }),
            pod("mail-1", "mail", {
              state: "waits",
              why: "CrashLoopBackOff",
              restarts: 7,
              last_why: "OOMKilled",
              last_code: 137,
            }),
          ],
          work: [work("api", 1), work("mail", 0)],
          uses: { "api-1": [120, 300 << 20] },
          notes: ["Error from server (Forbidden): jobs.batch is forbidden"],
          error: null,
        };
      case "kube.log.open":
        return { id: 1 };
      case "kube.log.read":
        if (Number(p.after)) return { lines: [], at: p.after, ended: false };
        return {
          lines: [{ pod: "api-1", container: "app", stamp: at(0), line: "INFO tea is ready" }],
          at: 1,
          ended: false,
        };
      case "kube.forward":
        this.forwards = [
          { id: 1, connection: p.connection, namespace: "shop", kind: p.kind, name: p.name, port: p.port, local: 8080, is: "on", why: "", production: false },
        ];
        return { id: 1, local: 8080 };
      case "kube.forward.stop":
        this.forwards = [];
        return {};
      case "kube.forwards":
        return { forwards: this.forwards };
      case "kube.things":
        return {
          things: [{ kind: "Secret", name: "db", namespace: "shop", type: "Opaque", keys: ["password"] }],
          notes: [],
        };
      case "kube.around":
        return p.what === "network"
          ? {
              services: [{ kind: "Service", name: "api", namespace: "shop", type: "ClusterIP", ports: [{ port: 80, to: 8080 }] }],
              addresses: [{ kind: "Ingress", name: "web", namespace: "shop", rules: [{ url: "https://shop.example.com/api", to: "api" }] }],
              policies: [],
              notes: [],
            }
          : {
              containers: [{ name: "app", first: false, asks: { cpu: "250m" }, may: { memory: "1Gi" }, probes: [] }],
              scaled: [],
              space: [],
              notes: [],
            };
      case "kube.text":
        return { text: "kind: Deployment\nmetadata:\n  name: api\n" };
      case "kube.data":
        return { value: "made-up" };
      default:
        return {};
    }
  }
}

async function openWith(page: Page, daemon: Daemon) {
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage(async (text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = (m.params?.params ?? {}) as P;
      let reply: object;
      if (command.startsWith("kube."))
        reply = await daemon.answer(command, p).then(
          (result) => ({ result }),
          (e: Error) => ({ error: { code: -32000, message: e.message } }),
        );
      else if (/^(session|events)\./.test(command)) reply = { result: {} };
      else reply = { error: { code: -32000, message: "not in this test" } };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const { openFolder, openView } = await import("/src/core/layout.ts" as string);
    openFolder("/pretend/shop");
    openView("kube", { singleton: true, where: "main" });
  });
}

test("a command fetches a kubeconfig, and its clusters are kept under names", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await expect(page.getByText("There is no kubeconfig in the usual place")).toBeVisible();
  await page.getByRole("button", { name: "With a command" }).click();
  await page.getByRole("textbox", { name: "Command" }).fill("aws eks update-kubeconfig --name shop");
  await page.locator(".kube-view").getByRole("button", { name: "Run", exact: true }).click();
  await expect(page.getByRole("textbox", { name: "Name for shop-test" })).toHaveValue("shop-test");
  // The other one is known as production, and says what it runs.
  await page.getByRole("checkbox", { name: /shop-prod/ }).check();
  await expect(page.getByText("aws eks get-token --cluster-name shop-prod")).toBeVisible();
  await expect(page.getByRole("textbox", { name: /Name for arn/ })).toHaveValue("shop-prod");
  await page.getByRole("button", { name: "Test", exact: true }).last().click();
  await expect(page.getByText(/the sign-in ran out/)).toBeVisible();
  await page.getByRole("button", { name: "Save 2 connections" }).click();
  await expect(page.getByRole("option", { name: /api/ })).toBeVisible();
  const [first, second] = daemon.of("kube.save");
  expect(first).toMatchObject({
    connection: { name: "shop-test", production: false, command: "aws eks update-kubeconfig --name shop" },
    from: { pending: "new-1" },
  });
  expect(second).toMatchObject({ connection: { name: "shop-prod", production: true } });
  // What was fetched and not kept goes.
  await expect.poll(() => daemon.of("kube.look").some((p) => p.forget === "new-1")).toBe(true);
});

test("workloads say what is wrong; a log, a port, a namespace and another cluster", async ({ page }) => {
  const daemon = new Daemon();
  daemon.connections = [
    connection("shop-test"),
    connection("shop-prod", { production: true, color: "#d93025" }),
  ];
  await openWith(page, daemon);
  const mail = page.getByRole("option", { name: /mail/ });
  await expect(mail).toContainText("0 of 1 ready. Fails and starts again, it used more memory");
  await expect(page.getByText("You may not see everything here: jobs.")).toBeVisible();
  await page.getByRole("button", { name: "In trouble: 1" }).click();
  await expect(page.getByRole("option")).toHaveCount(1);
  await page.getByRole("button", { name: "In trouble: 1" }).click();

  const api = page.getByRole("option", { name: /api/ });
  await api.getByRole("button", { name: "8080" }).click();
  await expect(page.getByRole("menuitem", { name: "Stop forwarding" })).toBeVisible();
  await page.keyboard.press("Escape");
  const ports = page.getByRole("region", { name: "Ports on this computer" });
  await expect(ports).toContainText("localhost:8080");
  await ports.getByRole("button", { name: "Stop localhost:8080" }).click();
  await expect(ports).toHaveCount(0);

  await api.locator(".box-name").click();
  await expect(page.getByText("tea is ready")).toBeVisible();
  expect(daemon.of("kube.log.open")[0]).toMatchObject({ selector: "app=api", namespace: "shop" });

  await page.getByRole("button", { name: "Namespace: shop" }).click();
  await page.getByRole("option", { name: "other" }).click();
  await expect.poll(() => daemon.of("kube.overview").pop()?.namespace).toBe("other");

  await page.getByRole("button", { name: "Connection: shop-test" }).click();
  await page.getByRole("menuitemradio", { name: /shop-prod/ }).click();
  await expect(page.locator(".kafka-head.production")).toContainText("Production");
});

test("a value of a secret is read only when it is asked for", async ({ page }) => {
  const daemon = new Daemon();
  daemon.connections = [connection("shop-test")];
  await openWith(page, daemon);
  await page.getByRole("button", { name: "Config", exact: true }).click();
  await page.getByRole("option", { name: /db/ }).click();
  await expect(page.getByText("••••••••")).toBeVisible();
  expect(daemon.of("kube.data")).toHaveLength(0);
  await page.getByRole("button", { name: "Show", exact: true }).click();
  await expect(page.getByText("made-up")).toBeVisible();
  await page.getByRole("button", { name: "Hide", exact: true }).click();
  await expect(page.getByText("made-up")).toHaveCount(0);
});

test("the keyboard leads through workloads, their pods and every page", async ({ page }) => {
  const daemon = new Daemon();
  daemon.connections = [connection("shop-test")];
  await openWith(page, daemon);
  const row = (name: RegExp) => page.getByRole("option", { name });
  await expect(row(/^api|api /).first()).toBeVisible();
  await page.locator(".kube-list").focus();
  await page.keyboard.press("Home");
  const first = await page.locator(".kube-list .on").first().innerText();
  await page.keyboard.press("ArrowDown");
  await expect(page.locator(".kube-list .on").first()).not.toHaveText(first);
  // Into it: its pods; the letters turn the page beside the list.
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("option")).toHaveCount(3);
  await page.keyboard.press("n");
  await expect(page.getByText("shop.example.com/api")).toBeVisible();
  await page.keyboard.press("r");
  await expect(page.getByText("25 % of a core")).toBeVisible();
  await page.keyboard.press("m");
  await expect(page.getByText("kind: Deployment")).toBeVisible();
  await page.keyboard.press("l");
  await expect(page.getByText("tea is ready")).toBeVisible();
  // Still in the list, and out again.
  await page.keyboard.press("/");
  await expect(page.getByRole("textbox", { name: "Filter" })).toBeFocused();
});
