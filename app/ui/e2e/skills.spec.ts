import { expect, type Page, test } from "@playwright/test";

/** Skills that are made up: no folder is read. */
type P = Record<string, unknown>;
const skill = (name: string, more: P = {}) => ({
  name,
  about: `About ${name}`,
  from: "own",
  of: "",
  root: null,
  dir: `/pretend/home/skills/${name}`,
  files: [],
  programs: [],
  problem: null,
  sum: `sum-${name}`,
  stands: "on",
  ...more,
});

class Daemon {
  skills = [
    skill("order-tests", {
      about: "Tests of orders in Java and Kotlin, with a database in a container",
      from: "project",
      root: "/pretend/shop",
      dir: "/pretend/shop/.agents/skills/order-tests",
      files: ["run.sh"],
      programs: ["run.sh"],
      stands: "asks",
    }),
    skill("release-notes", { about: "Write release notes from the commits since the last tag" }),
    skill("flyway", { about: "Write a migration", from: "tool", of: "Claude Code", dir: "/home/me/.claude/skills/flyway", stands: "elsewhere" }),
  ];
  asked: [string, P][] = [];
  of = (command: string) => this.asked.filter(([c]) => c === command).map(([, p]) => p);
  answer(command: string, p: P): object {
    this.asked.push([command, p]);
    const put = (name: unknown, more: P) => {
      this.skills = this.skills.map((s) => (s.name === name ? { ...s, ...more } : s));
    };
    switch (command) {
      case "ai.skills.list":
        return { lent: true, skills: this.skills };
      case "ai.skills.read":
        if (p.file === "run.sh") return { text: "./gradlew orderTest" };
        return { text: "---\nname: x\ndescription: y\n---\n\n# How\n\nUse *Testcontainers*.\n" };
      case "ai.skills.allow":
        put("order-tests", { stands: "on" });
        return {};
      case "ai.skills.take":
        this.skills = [...this.skills, skill("flyway")];
        return { name: "flyway" };
      case "ai.skills.save": {
        const name = /name: (\S+)/.exec(String(p.text))?.[1] ?? "";
        if (name === "Big") throw new Error("its name may have small letters only");
        this.skills = [...this.skills, skill(name)];
        return { name };
      }
      case "ai.skills.fetch":
        return { skills: [skill("sagas", { from: "tool", of: "brought", dir: "/cache/sagas", stands: "elsewhere" })] };
      case "file.delete":
        this.skills = this.skills.filter((s) => s.dir !== `${p.root}/${p.path}`);
        return { trash_id: "t1" };
      case "file.restore":
        this.skills = [...this.skills, skill("order-tests", { from: "project", root: "/pretend/shop", dir: "/pretend/shop/.agents/skills/order-tests" })];
        return {};
      case "settings.set":
        put("release-notes", { stands: (p.value as string[]).includes("release-notes") ? "off" : "on" });
        return {};
      default:
        return {};
    }
  }
}

async function openWith(page: Page, daemon: Daemon) {
  await page.route("**/__daemon", (r) => r.fulfill({ json: { url: "ws://127.0.0.1:9/pretend", token: "x" } }));
  await page.routeWebSocket(/pretend/, (ws) => {
    ws.onMessage((text) => {
      const m = JSON.parse(String(text));
      const command = String(m.params?.command ?? m.method);
      let reply: object;
      if (/^(ai\.skills\.|settings\.set|file\.(delete|restore))/.test(command))
        try {
          reply = { result: daemon.answer(command, (m.params?.params ?? m.params ?? {}) as P) };
        } catch (e) {
          reply = { error: { code: -32000, message: (e as Error).message } };
        }
      else if (command === "ai.accounts") reply = { result: { agents: [], accounts: [] } };
      else if (/^(session|events)\./.test(command)) reply = { result: {} };
      else reply = { error: { code: -32000, message: "not in this test" } };
      ws.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, ...reply }));
    });
  });
  await page.goto("/");
  await expect(page.locator(".statusbar")).toBeVisible();
  await page.evaluate(async () => {
    (await import("/src/core/layout.ts" as string)).openFolder("/pretend/shop");
    (await import("/src/core/commands.ts" as string)).runCommand("agents.skills");
  });
}
const row = (page: Page, name: string) => page.getByRole("group", { name, exact: true });

test("skills are looked at, allowed, switched, taken and written", async ({ page }) => {
  const daemon = new Daemon();
  await openWith(page, daemon);
  // One with programs is read before agents get it.
  await expect(row(page, "order-tests")).toContainText("Has programs");
  await row(page, "order-tests").getByRole("button", { name: "Look…" }).click();
  const detail = page.getByRole("complementary", { name: "order-tests" });
  await expect(detail.getByRole("heading", { name: "How" })).toBeVisible();
  await detail.getByRole("button", { name: "run.sh" }).click();
  await expect(detail).toContainText("./gradlew orderTest");
  await expect(detail.getByRole("button", { name: "run.sh" })).toHaveAttribute("aria-pressed", "true");
  await expect(detail.getByRole("button", { name: "SKILL.md" })).toHaveAttribute("aria-pressed", "false");
  if (process.env.SHOTS) {
    await page.waitForTimeout(300);
    await page.screenshot({ path: `${process.env.SHOTS}/skills.png` });
  }
  await detail.getByRole("button", { name: "Allow it" }).click();
  await expect(detail.getByRole("button", { name: "Allow it" })).toBeHidden();
  expect(daemon.of("ai.skills.allow")[0]).toMatchObject({ sum: "sum-order-tests" });

  await row(page, "release-notes").getByRole("switch").click();
  await expect.poll(() => daemon.of("settings.set")[0]).toMatchObject({ key: "ai.skills.off", value: ["release-notes"] });

  // One of the project goes to the trash, and comes back.
  const more = async () => {
    await row(page, "order-tests").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Delete…" }).click();
    await page.getByRole("option", { name: /^Delete/ }).or(page.getByRole("button", { name: "Delete", exact: true })).first().click();
  };
  await more();
  await expect(row(page, "order-tests")).toBeHidden();
  expect(daemon.of("file.delete")).toMatchObject([{ root: "/pretend/shop", path: ".agents/skills/order-tests" }]);
  await page.getByRole("button", { name: "Restore" }).click();
  await expect(row(page, "order-tests")).toBeVisible();

  // From another tool: looked at, then taken as it was seen.
  await row(page, "flyway").getByRole("button", { name: "Look at flyway" }).click();
  await page.getByRole("button", { name: "Take it" }).click();
  await expect.poll(() => daemon.of("ai.skills.take")[0]).toMatchObject({ sum: "sum-flyway" });

  // One can count for every message.
  await row(page, "release-notes").getByRole("switch").click();
  await row(page, "release-notes").click({ button: "right" });
  await page.getByRole("menuitemradio", { name: /Always on/ }).click();
  await expect
    .poll(() => daemon.of("settings.set").find((p) => p.key === "ai.skills.always"))
    .toMatchObject({ value: ["release-notes"] });

  await page.getByLabel("Search the skills").fill("migration");
  await expect(row(page, "release-notes")).toBeHidden();
  await page.getByLabel("Search the skills").fill("");

  const anew = page.getByRole("button", { name: "New skill" });
  await anew.click();
  await page.getByRole("menuitem", { name: /Bring one in/ }).click();
  await page.getByLabel("Address or path").fill("https://git.example/team/skills");
  await page.getByRole("button", { name: "Look", exact: true }).click();
  await expect(page.getByRole("complementary", { name: "sagas" })).toBeVisible();

  await anew.click();
  await page.getByRole("menuitem", { name: "Write one", exact: true }).click();
  const text = page.getByLabel("Text of the skill");
  await text.fill("---\nname: Big\ndescription: x\n---\nwords");
  await page.getByRole("button", { name: "Keep it" }).click();
  await expect(page.getByRole("alert")).toContainText("small letters");
  await text.fill("---\nname: kafka-tests\ndescription: x\n---\nwords");
  // A script goes with it.
  await page.getByRole("button", { name: "Add a file" }).click();
  await page.getByRole("menuitem", { name: /New file/ }).click();
  const name = page.getByLabel("Name of the file in the skill");
  await name.fill("scripts/check.sh");
  await name.press("Enter");
  const script = page.getByLabel("Text of scripts/check.sh");
  await expect(script).toHaveValue(/^#!/);
  await script.fill("#!/bin/sh\n./gradlew test\n");
  await page.getByRole("button", { name: "Add a file" }).click();
  await page.getByRole("menuitem", { name: /New file/ }).click();
  await name.fill("notes.md");
  await name.press("Enter");
  await page.getByRole("button", { name: "Remove notes.md" }).click();
  await page.getByRole("button", { name: "scripts/check.sh", exact: true }).click();
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/skill-new.png` });
  await page.getByRole("button", { name: "Keep it" }).click();
  await expect(row(page, "kafka-tests")).toBeVisible();
  expect(daemon.of("ai.skills.save").at(-1)).toMatchObject({
    files: [{ path: "scripts/check.sh", text: "#!/bin/sh\n./gradlew test\n" }],
    gone: [],
  });
});
