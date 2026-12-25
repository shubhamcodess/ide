import { expect, type Page, test } from "@playwright/test";

const jvm = (o: Record<string, unknown>) => ({
  pid: 1,
  name: "shop.Till",
  up_ms: 200_000,
  debug: "ready",
  port: 5005,
  root: "/pretend/shop",
  tool: false,
  run: null,
  ...o,
});

/** A service that tells of made-up JVMs and writes down who was joined. */
async function withJvms(page: Page) {
  const told: { command: string; p: Record<string, unknown> }[] = [];
  await page.route("**/__daemon", (r) =>
    r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }),
  );
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      const p = m.params?.params ?? {};
      const send = (o: object) => ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...o }));
      const answer = (result: unknown) => send({ result });
      if (/^(session|events)\./.test(command)) return answer({});
      if (command === "run.processes")
        return answer({
          processes: [
            jvm({}),
            jvm({ pid: 2, name: "shop.Sleepy", debug: "asleep", port: null }),
            jvm({ pid: 3, name: "pay.jar", debug: "off", port: null, root: null }),
          ],
        });
      if (command === "run.process.debug") return answer({ port: 5009 });
      if (command === "debug.attach") {
        told.push({ command, p });
        return answer({
          session: `d${told.length}`,
          root: p.root,
          language: "java",
          breakpoints: [],
        });
      }
      if (command === "debug.events") return;
      return send({ error: { code: -32000, message: `not here: ${command}` } });
    });
  });
  await page.goto("/");
  return told;
}

const ask = (page: Page) =>
  page.evaluate(async () => {
    const { runCommand } = await import("/src/core/commands.ts" as string);
    runCommand("debug.attach");
  });

test("a running application is joined from the list", async ({ page }) => {
  const told = await withJvms(page);
  await ask(page);
  await page.getByRole("option", { name: /^Till/ }).click();
  await expect.poll(() => told.length).toBe(1);
  expect(told[0]?.p).toMatchObject({ port: 5005, root: "/pretend/shop" });

  // Joined, it is told apart; one that sleeps is asked for its port first.
  await ask(page);
  await expect(page.getByRole("option", { name: /^Till.*here/ })).toBeVisible();
  await page.getByRole("option", { name: /^Sleepy/ }).click();
  await expect.poll(() => told.length).toBe(2);
  expect(told[1]?.p).toMatchObject({ port: 5009 });
});

test("one that was started without a debugger says what to do", async ({ page }) => {
  const told = await withJvms(page);
  await ask(page);
  await page.getByRole("option", { name: /^pay\.jar/ }).click();
  await expect(page.getByRole("button", { name: "Copy the option" })).toBeVisible();
  expect(told).toEqual([]);
});
