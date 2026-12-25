import { expect, type Page, test } from "@playwright/test";

/** A stopped program that is made up: `till` has a `sum` that can be given. */
async function stoppedIn(page: Page, language: string, run?: string, written: string[] = []) {
  let sum = "3";
  const asked: string[] = [];
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? {};
      const answer = (result: unknown) =>
        ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result }));
      const no = (message: string) =>
        ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, error: { code: -32000, message } }));
      if (/^(session|events)\./.test(command)) return answer({});
      if (command === "debug.attach")
        return answer({ session: "d1", root: "/pretend", language, breakpoints: [] });
      if (command === "debug.events")
        return p.after
          ? undefined
          : answer({
              events: [{ n: 1, event: "stopped", body: { threadId: 1, reason: "breakpoint" } }],
              last: 1,
              ended: false,
            });
      if (command === "debug.stack")
        return answer({ thread: 1, frames: [{ id: 5, name: "total", line: 3, path: null }] });
      if (command === "debug.scopes") return answer({ scopes: [{ name: "Local", reference: 1 }] });
      if (command === "debug.variables")
        return answer({
          variables:
            p.reference === 1
              ? [
                  { name: "sum", value: sum, type: "int", reference: 0 },
                  { name: "till", value: "Till@7", type: "Till", reference: 2 },
                ]
              : p.reference === 2
                ? [
                    { name: "name", value: '"tea"', type: "String", reference: 0 },
                    { name: "count", value: "5", type: "int", reference: 0 },
                  ]
                : [],
        });
      if (command === "debug.request" && p.request === "setVariable") {
        sum = p.arguments.value;
        return answer({});
      }
      if (command === "debug.evaluate") {
        asked.push(p.expression);
        if (p.expression.startsWith("no")) {
          const why = "Unresolved reference 'no'.";
          return language === "java" ? no(why) : answer({ result: why, type: null, reference: 0 });
        }
        return answer({ result: "42", type: language === "java" ? "int" : null, reference: 0 });
      }
      if (command === "run.profile.list")
        return answer({
          profiles: [{ name: "Till", run: "r1", root: "/pretend", kind: "main", main: "shop.Till" }],
        });
      if (command === "run.list")
        return answer({
          runs: [{ run: "r1", status: "running", started_ms: 1, began: 0, ports: {}, restarts: 0 }],
        });
      if (command === "run.logs")
        return answer({
          status: "running",
          last: written.length,
          lines: written
            .map((text, i) => ({ n: i + 1, text }))
            .filter((l) => l.n > (p.after ?? 0)),
        });
      no("not in this test");
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async (run) => {
    const w = window as unknown as { copied: string };
    navigator.clipboard.writeText = async (t: string) => {
      w.copied = t;
    };
    const { openFolder } = await import("/src/core/layout.ts" as string);
    const { attach } = await import("/src/editor/debug.ts" as string);
    openFolder("/pretend");
    await attach({ name: "Till", root: "/pretend", port: 1, run });
  }, run);
  await expect(page.getByRole("treeitem", { name: /till/ })).toBeVisible();
  return asked;
}

for (const language of ["java", "kotlin"])
  test(`a stopped ${language} program: evaluate, open, copy, set`, async ({ page }) => {
    const asked = await stoppedIn(page, language);
    await page.getByRole("button", { name: /^Evaluate an expression/ }).click();
    const panel = page.getByRole("dialog", { name: "Evaluate" });
    const box = panel.getByRole("combobox").or(panel.getByRole("textbox")).first();
    await expect(box).toBeFocused();

    // Several lines; what is wrong is said as wrong, not as a value.
    await box.pressSequentially("work(1");
    await page.keyboard.press("Shift+Enter");
    await box.pressSequentially(")");
    await page.keyboard.press("Enter");
    await expect(panel.locator(".debug-value")).toContainText("42");
    expect(asked).toEqual(["work(1\n)"]);
    await box.fill("no");
    await page.keyboard.press("Enter");
    await expect(panel.locator(".debug-said.bad")).toContainText("Unresolved");
    await expect(panel.getByRole("button", { name: /^Copy the value/ })).toHaveCount(1);

    // A name is not evaluated: it opens as what it is, and can be copied.
    await box.fill("till");
    await page.keyboard.press("Enter");
    await expect(panel.locator(".debug-value")).toHaveCount(3);
    expect(asked).toHaveLength(2);
    await panel.locator(".debug-value").first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Copy as JSON" }).click();
    await expect
      .poll(() => page.evaluate(() => (window as unknown as { copied: string }).copied))
      .toBe('{\n  "name": "tea",\n  "count": 5\n}');
    await expect(panel).toBeVisible();

    // It is given a value, and the window says so too.
    await box.fill("sum");
    await page.keyboard.press("Enter");
    await panel.locator(".debug-said").dblclick();
    await page.getByRole("textbox", { name: "New value of sum" }).fill("40");
    await page.keyboard.press("Enter");
    await expect(panel.locator(".debug-value")).toContainText("40");
    await page.keyboard.press("Escape");
    await expect(panel).toHaveCount(0);
    await expect(page.getByRole("treeitem", { name: /sum/ })).toContainText("40");
  });

test("the log of what is debugged stands beside the values and grows", async ({ page }) => {
  const written = ["till opened"];
  await stoppedIn(page, "java", "r1", written);
  const log = page.locator(".debug-log");
  await expect(log).toContainText("till opened");
  written.push("order 7 is paid");
  await expect(log).toContainText("order 7 is paid");
  await expect(page.getByRole("treeitem", { name: /till/ })).toBeVisible();
  // It can be switched off, and has a tab of its own.
  await page.getByRole("button", { name: "Log beside it" }).click();
  await expect(log).toHaveCount(0);
  await page.locator(".debug-view").getByRole("button", { name: "Log", exact: true }).click();
  await expect(page.locator(".debug-part .run-out")).toContainText("order 7 is paid");
});

test("the SQL a service sends stands under its request, and equal ones are one", async ({
  page,
}) => {
  const at = "2026-12-25T10:00:00.000+05:30 DEBUG 7 --- [exec-1]";
  const written = [`${at} o.s.web.servlet.DispatcherServlet : GET "/orders", parameters={}`];
  await stoppedIn(page, "java", "r1", written);
  const view = page.locator(".debug-view");
  await view.getByRole("button", { name: "SQL", exact: true }).click();
  // Not switched on: it offers to start again with it, and says what that does.
  await expect(view).toContainText("Nothing is written into the project");
  await expect(view.getByRole("button", { name: "Start again with SQL" })).toBeVisible();
  for (const id of [4, 5, 6])
    written.push(
      `${at} org.hibernate.SQL : select c1_0.name from customer c1_0 where c1_0.id=?`,
      `${at} org.hibernate.orm.jdbc.bind : binding parameter (1:BIGINT) <- [${id}]`,
    );
  const request = view.getByRole("region", { name: "GET /orders" });
  await expect(request).toContainText("3 queries");
  await expect(request.getByRole("listitem")).toHaveCount(1);
  await expect(request).toContainText("where c1_0.id=6");
  await expect(request.getByText("3 times", { exact: true })).toBeVisible();
  await request.getByRole("button", { expanded: false }).click();
  await expect(request).toContainText("N+1");
  await expect(request.getByRole("button", { name: "Open as a query" })).toBeVisible();
});
