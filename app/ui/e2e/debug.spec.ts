import { expect, type Page, test } from "@playwright/test";

/** A stopped program that is made up: `till` has a `sum` that can be given. */
async function stoppedIn(page: Page, language: string) {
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
      no("not in this test");
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    const w = window as unknown as { copied: string };
    navigator.clipboard.writeText = async (t: string) => {
      w.copied = t;
    };
    const { openFolder } = await import("/src/core/layout.ts" as string);
    const { attach } = await import("/src/editor/debug.ts" as string);
    openFolder("/pretend");
    await attach({ name: "Till", root: "/pretend", port: 1 });
  });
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
