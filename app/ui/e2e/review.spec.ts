import { expect, type Page, test } from "@playwright/test";

/** A review and its server that are made up: nothing here reaches a real one. */
type P = Record<string, unknown>;
test.use({ actionTimeout: 6_000 });
const OWN = "/pretend/org/shop";
const COPY = "/pretend/org/shop.worktrees/pr-7";
const HEAD = "b".repeat(40);
const BASE = "a".repeat(40);
const lines = (two: string) =>
  Array.from({ length: 40 }, (_, i) => (i === 1 ? two : `fun line${i + 1}() = ${i + 1}`)).join("\n") + "\n";
const file = (path: string, status: string, more: object = {}) => ({
  path,
  old_path: null,
  status,
  viewed: false,
  since: false,
  risky: false,
  ...more,
});
const profile = (name: string, root: string, more: object = {}) => ({
  name,
  root,
  kind: "main",
  main: "com.example.shop.ShopKt",
  launch: "direct",
  args: [`--data=${OWN}/data`],
  vm_args: [],
  env: {},
  props: {},
  secret_env: {},
  secret_props: {},
  dev_profile: true,
  framework_tuning: true,
  ports: [],
  depends_on: [],
  compile: true,
  ...more,
});
const pull = (repo: string, number: number, title: string) => ({
  number,
  title,
  url: `https://github.com/acme/${repo}/pull/${number}`,
  draft: false,
  state: "open",
  author: "ann",
  created: "2026-12-01T10:00:00Z",
  updated: "2026-12-20T10:00:00Z",
  head: "tea",
  base: "main",
  sha: HEAD,
  base_sha: BASE,
  fork: false,
  files: 3,
  added: 12,
  removed: 4,
  clash: false,
  decision: null,
  checks: "ok",
  comments: 2,
  asked: true,
  own: false,
  given: false,
  reviewers: [],
  teams: 0,
  assignees: [],
});

class Daemon {
  files = [
    file("shop-service/src/main/kotlin/com/example/shop/orders/OrderCompletionPolicyService.kt", "modified"),
    file("shop-service/src/main/kotlin/com/example/shop/Tea.kt", "added"),
    file("pom.xml", "modified", { risky: true }),
  ];
  drafts: P[] = [];
  runs = new Map<string, P>([
    ["r1", profile("shop", OWN)],
    ["r2", profile("shop-with-key", OWN, { main: "com.example.shop.OtherKt", secret_env: { API_KEY: "run/key" } })],
  ]);
  there = true;
  asked: [string, P][] = [];
  of = (command: string) => this.asked.filter(([c]) => c === command).map(([, p]) => p);
  answer(command: string, p: P): object | undefined {
    this.asked.push([command, p]);
    switch (command) {
      case "git.review.get":
        return {
          review:
            p.root === COPY && this.there
              ? {
                  number: 7,
                  remote: "origin",
                  server: "github.com",
                  repo: "acme/shop",
                  title: "Complete an order only when everything in it was sent",
                  fork: false,
                  base: "main",
                  from: BASE,
                  head: HEAD,
                  since: null,
                  newer: null,
                  new_commits: 0,
                  newer_risky: false,
                  home: OWN,
                  changed: 0,
                  files: this.files,
                }
              : null,
        };
      case "git.review.viewed":
        this.files = this.files.map((f) =>
          (p.paths as string[]).includes(f.path) ? { ...f, viewed: !!p.viewed } : f,
        );
        return {};
      case "git.review.settings":
        return {
          fork: false,
          from: OWN,
          sources: [{ path: OWN, branch: "main" }],
          files: [{ path: ".env", secret: true, state: "new" }],
        };
      case "git.review.copy":
        return { copied: p.files, left: [] };
      case "git.review.remove":
        this.there = false;
        return { home: OWN };
      case "git.review.looked":
        return {};
      case "git.file": {
        const text = p.path === this.files[1]?.path && p.rev === BASE ? null : lines(p.rev === BASE ? "fun tea() = 1" : "fun tea() = 2");
        return { repo: COPY, path: p.path, text, exists: text !== null, binary: false, too_large: false };
      }
      case "file.read":
        return { text: lines("fun tea() = 2"), version: "v1" };
      case "doc.open":
        return { id: 1, version: 1, language: "kotlin", tokens: [], issues: [], text: p.text };
      case "pulls.threads":
        return {
          repo: "acme/shop",
          server: "github.com",
          threads: [],
          drafts: this.drafts,
          me: "bob",
          own: false,
          open: true,
          more: false,
          at: 1,
          problem: null,
        };
      case "pulls.draft.save":
        this.drafts = [...this.drafts.filter((d) => d.id !== (p.item as P).id), p.item as P];
        return {};
      case "pulls.draft.drop":
        this.drafts = this.drafts.filter((d) => !(p.ids as unknown[]).includes(d.id));
        return {};
      case "pulls.review.plan": {
        const only = p.only as string[] | undefined;
        const meant = this.drafts.filter((d) => d.kind === "comment" && (!only || only.includes(String(d.id))));
        return {
          repo: "acme/shop",
          server: "github.com",
          body: "",
          threads: meant.map((d) => ({
            id: d.id,
            send: { path: d.path, side: "RIGHT", line: d.to, body: d.body },
          })),
          replies: [],
          beside: 0,
          problems: [],
          stamp: "s1",
        };
      }
      case "pulls.review.send": {
        const only = p.only as string[] | undefined;
        this.drafts = only ? this.drafts.filter((d) => !only.includes(String(d.id))) : [];
        return { sent: true, url: "https://github.com/acme/shop/pull/7" };
      }
      case "repo.scan":
      case "repo.dashboard":
        return {
          repos: ["shop", "stock", "mail"].map((name) => ({
            repo: `/pretend/org/${name}`,
            host: "github.com",
            owner: "acme",
            worktrees: [{ path: `/pretend/org/${name}`, branch: "main", status: {} }],
          })),
        };
      case "pulls.list":
        return {
          repos: (p.roots as string[]).map((root) => {
            const name = String(root.split("/").pop());
            return {
              server: "github.com",
              repo: `acme/${name}`,
              root,
              remote: "origin",
              at: p.kept ? null : Date.now() / 1000,
              total: p.kept ? null : 1,
              pulls: p.kept ? [] : [pull(name, 7, `Tea for the ${name}`)],
              problem: null,
            };
          }),
        };
      case "run.profile.list":
        return {
          profiles: [...this.runs].map(([run, r]) => ({ run, ws: "w", name: r.name, root: r.root, kind: r.kind, main: r.main })),
        };
      case "run.list":
        return { runs: [] };
      case "run.group.list":
        return { groups: [] };
      case "run.profile.get":
        return { profile: this.runs.get(String(p.run)) };
      case "run.profile.save": {
        const run = `n${this.runs.size}`;
        this.runs.set(run, p.profile as P);
        return { run };
      }
      case "run.profile.remove":
        this.runs.delete(String(p.run));
        return {};
      default:
        return undefined;
    }
  }
}

async function openWith(page: Page, daemon: Daemon, review = true) {
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const found = daemon.answer(command, (m.params?.params ?? {}) as P);
      let reply: object;
      if (found) reply = { result: found };
      else if (/^(session|events)\./.test(command)) reply = { result: {} };
      else reply = { error: { code: -32000, message: `not in this test: ${command}` } };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(
    async ([own, copy, review]) => {
      const layout = await import("/src/core/layout.ts" as string);
      layout.openFolder(own, { name: "Tea org" });
      if (!review) return;
      layout.openFolder(copy, { name: "Review shop #7", from: layout.ws().id });
      const r = await import("/src/core/review.ts" as string);
      await r.loadReview(copy);
      r.showReview();
      r.openChanged(copy, r.reviewOf(copy).files[0].path, "split");
    },
    [review ? "/pretend/org" : OWN, COPY, review] as const,
  );
}
const shot = (page: Page, name: string) =>
  process.env.SHOTS
    ? page.waitForTimeout(400).then(() => page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }))
    : undefined;

/** Points at a line of the new text and returns where its + is. */
async function plusAt(page: Page, of: string) {
  const box = await page.locator(".cm-line", { hasText: of }).last().boundingBox();
  if (!box) throw new Error("no such line");
  await page.mouse.move(box.x + 120, box.y + box.height / 2);
  const plus = page.locator(".cm-gutterElement.near .talk-plus");
  await expect(plus).toHaveCSS("opacity", "1");
  return plus;
}

test("a line is commented on with its +, alone or as a part of the review", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  const bar = page.getByRole("toolbar", { name: "Review of #7" });
  await expect(bar).toContainText("0 of 3 viewed");
  await expect(page.locator(".cm-line", { hasText: "fun tea() = 2" })).toBeVisible();
  await (await plusAt(page, "fun tea() = 2")).click();
  await page.getByRole("textbox", { name: /comment/i }).fill("Why two?");
  await shot(page, "r-split");
  await page.getByRole("button", { name: "Comment now" }).click();
  await expect.poll(() => daemon.of("pulls.review.send").length).toBe(1);
  expect(daemon.of("pulls.review.send")[0]?.only).toHaveLength(1);
  expect(daemon.of("pulls.draft.save")[0]).toMatchObject({ item: { from: 2, to: 2, side: "new" } });

  // Over several lines, and kept until the review is finished.
  const plus = await plusAt(page, "fun line3()");
  const from = await plus.boundingBox();
  const to = await page.locator(".cm-line", { hasText: "fun line5()" }).last().boundingBox();
  if (!from || !to) throw new Error("nothing to drag");
  await page.mouse.move(from.x + 8, from.y + 8);
  await page.mouse.down();
  await page.mouse.move(to.x + 5, to.y + 8, { steps: 4 });
  await page.mouse.up();
  await page.getByRole("textbox", { name: /comment/i }).fill("These three belong together.");
  await page.getByRole("button", { name: "Start a review" }).click();
  await expect.poll(() => daemon.drafts[0]).toMatchObject({ from: 3, to: 5 });
  await expect(bar.getByRole("button", { name: "Finish review 1" })).toBeVisible();

  await page.getByRole("checkbox", { name: "Viewed", exact: true }).last().check();
  await expect(bar).toContainText("1 of 3 viewed");
  await bar.getByRole("button", { name: "Finish review 1" }).click();
  const sheet = page.getByRole("dialog", { name: "Finish review" });
  await sheet.getByRole("textbox", { name: "Summary" }).fill("Good work.");
  await sheet.getByRole("button", { name: "Approve", exact: true }).click();
  await shot(page, "r-finish");
  await sheet.getByRole("button", { name: /^Send/ }).click();
  await expect(sheet.getByText("Your review of #7 is sent.")).toBeVisible();
  expect(daemon.of("pulls.review.send")[1]).toMatchObject({ verdict: "approve" });
  expect(daemon.of("pulls.review.send")[1]?.only).toBeUndefined();
  await shot(page, "r-sent");
  await sheet.getByRole("button", { name: "Back to Tea org" }).click();
  await expect(bar).toBeHidden();
});

test("the sides stay level when a comment goes", async ({ page }) => {
  await openWith(page, new Daemon());
  const heights = () =>
    page.locator(".cm-mergeView .cm-content").evaluateAll((all) => all.map((e) => (e as HTMLElement).offsetHeight));
  await expect(page.locator(".cm-line", { hasText: "fun tea() = 2" })).toBeVisible();
  const [before] = await heights();
  await (await plusAt(page, "fun tea() = 2")).click();
  await expect(page.getByRole("textbox", { name: /comment/i })).toBeVisible();
  await expect.poll(async () => (await heights())[0]).toBeGreaterThan(Number(before) + 50);
  await page.getByRole("button", { name: "Discard" }).click();
  await expect.poll(heights).toEqual([before, before]);
});

test("the whole file has the same bar and the same +", async ({ page }) => {
  await openWith(page, new Daemon());
  await page.locator(".diff-bar").getByRole("button", { name: "Whole file" }).click();
  const bar = page.locator(".code-view .diff-bar");
  await expect(bar).toContainText("File 1 of 3");
  await plusAt(page, "fun line9()");
  await shot(page, "r-file");
  await bar.getByRole("button", { name: "Next file of the review" }).click();
  await expect(bar.filter({ visible: true })).toContainText("Tea.kt");
});

test("run settings come along, and go again with the copy", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  await page.getByRole("button", { name: "Set up to run…" }).click();
  const sheet = page.getByRole("dialog", { name: "Set up to run" });
  await expect(sheet.getByText("shop-with-key")).toBeVisible();
  await shot(page, "r-setup");
  await sheet.getByRole("button", { name: "Copy 3" }).click();
  await expect(sheet).toBeHidden();
  const made = daemon.of("run.profile.save").map((p) => p.profile as P);
  expect(made).toMatchObject([
    { name: "shop-pr-7", root: COPY, args: [`--data=${COPY}/data`] },
    { name: "shop-with-key-pr-7", root: COPY, secret_env: { API_KEY: "run/key" } },
  ]);
  expect(daemon.of("git.review.copy")[0]).toMatchObject({ from: OWN, files: [".env"] });

  await page.locator(".review-bar").getByRole("button", { name: "More" }).click();
  await page.getByText("Remove this copy and go back").click();
  await expect.poll(() => daemon.runs.size).toBe(2);
  await expect(page.locator(".review-bar")).toBeHidden();
});

test("only the pull requests of the project one works in are asked for", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon, false);
  await page.evaluate(async () => {
    const { openView } = await import("/src/core/layout.ts" as string);
    openView("pulls", { singleton: true, where: "left" });
  });
  await expect(page.getByText("Tea for the shop")).toBeVisible();
  const asked = () => daemon.of("pulls.list").filter((p) => !p.kept).map((p) => p.roots);
  expect(asked()).toEqual([[OWN]]);
  await shot(page, "r-pulls");
  await page.getByRole("button", { name: /^Repository/ }).click();
  await page.getByText("acme/mail").last().click();
  await expect(page.getByText("Tea for the mail")).toBeVisible();
  expect(asked()).toEqual([[OWN], ["/pretend/org/mail"]]);
});
