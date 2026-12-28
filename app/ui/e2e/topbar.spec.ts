import { expect, test } from "@playwright/test";

/** Long names on both sides, as in a real organisation: made up, nothing runs. */
test("nothing in the top bar lies on something else, however small the window", async ({ page }) => {
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  const root = "/pretend/orders-and-payments-microservices";
  const run = { run: "r1", name: "orders-and-payments-visits-service", kind: "java", root };
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const c = String(m.params?.command ?? m.method);
      const known: Record<string, unknown> = {
        "workspace.info": { workspaces: [{ id: "w", root }] },
        "lsp.build_state": { root, tool: "maven" },
        "git.file": { repo: { root }, text: "" },
        "git.status": { root, branch: "feat/a-long-branch-name-for-the-bar", upstream: null, ahead: 0, behind: 0, files: [], head: "a" },
        "run.profile.list": { profiles: [run] },
        "run.list": { runs: [{ ...run, state: "running", status: "running", started_ms: 1, ports: {} }] },
      };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: known[c] ?? {} }));
    });
  });
  await page.setViewportSize({ width: 1500, height: 500 });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async (r) => {
    // The room the window's own buttons take on macOS.
    document.documentElement.dataset.titlebar = "overlay";
    document.documentElement.style.setProperty("--frame-inset-left", "78px");
    (await import("/src/core/layout.ts" as string)).openFolder(r);
    (await import("/src/core/running.ts" as string)).setRepoHere({ root: r, build: true });
  }, root);
  await expect(page.locator(".branch-pick")).toBeVisible();
  await expect(page.locator(".run-bar")).toBeVisible();
  for (const width of [1920, 1500, 1300, 1241, 1200, 1101, 1099, 1000, 901, 880, 800, 765]) {
    await page.setViewportSize({ width, height: 500 });
    await page.waitForTimeout(60);
    const bad = await page.evaluate(() => {
      const bar = document.querySelector(".topbar") as HTMLElement;
      const all = [...bar.querySelectorAll<HTMLElement>("button")]
        .filter((b) => b.offsetWidth)
        .map((b) => ({ n: b.getAttribute("aria-label") || b.innerText || b.className, r: b.getBoundingClientRect(), cut: b.scrollWidth > b.clientWidth + 1 }))
        .sort((a, b) => a.r.left - b.r.left);
      const out = all.flatMap((b, i) => {
        const next = all[i + 1];
        return [
          ...(next && b.r.right > next.r.left + 0.5 ? [`${b.n} on ${next.n}`] : []),
          ...(b.r.right > innerWidth ? [`${b.n} out of the window`] : []),
          ...(b.cut ? [`${b.n} runs over`] : []),
        ];
      });
      return out;
    });
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/bar-${width}.png`, clip: { x: 0, y: 0, width, height: 44 } });
    expect.soft(bad, `${width} px`).toEqual([]);
  }
});
