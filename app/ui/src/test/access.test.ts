import { expect, it } from "vitest";
import { endText, rightsText } from "../core/access";
import { linksIn, refusalIn } from "../editor/termLinks";

const kinds = (t: string, b: string[] = []) =>
  linksIn(t, new Set(b)).map((l) => `${l.kind}:${t.slice(l.start, l.end)}`);

it("finds what can be clicked in a terminal line", () => {
  expect(kinds("commit 3f2a9bc1 (HEAD -> feature/pay, main)", ["feature/pay", "main"])).toEqual([
    "commit:3f2a9bc1",
    "branch:feature/pay",
    "branch:main",
  ]);
  expect(kinds("see (https://h.example/a/b?x=1). Closes #42")).toEqual([
    "web:https://h.example/a/b?x=1",
    "pull:#42",
  ]);
  expect(linksIn("[ERROR] /w/src/main/java/a/Pay.java:[12,8] cannot find symbol")[0]).toMatchObject(
    {
      kind: "file",
      path: "/w/src/main/java/a/Pay.java",
      line: 12,
      col: 8,
    },
  );
  expect(linksIn("\tat a.b.Pay.run(Pay.java:31)")[0]).toMatchObject({ path: "Pay.java", line: 31 });
  expect(linksIn("src/app.ts(4,2): error")[0]).toMatchObject({
    path: "src/app.ts",
    line: 4,
    col: 2,
  });
});

it("leaves words, numbers and versions alone", () => {
  expect(kinds("took 1234567 ms, defaced, e.g. github.com v1.2.3 &#39; a#1 12:30:45")).toEqual([]);
  expect(kinds("uuid 3f2a9bc1-0000-4000-8000-000000000000")).toEqual([]);
});

it("sees a refused sign-in through the colours", () => {
  expect(refusalIn("\x1b[31mfatal: Authentication failed for 'https://h/a/b'\x1b[0m\r\n")).toBe(
    "fatal: Authentication failed for 'https://h/a/b'\n",
  );
  expect(refusalIn("Everything up-to-date")).toBeNull();
});

it("says when a key ends and what it may do", () => {
  const now = Date.parse("2026-12-20T00:00:00Z");
  expect(endText("2026-12-31 23:59:59 UTC", now)).toEqual({ text: "ends in 11 days", soon: true });
  expect(endText("2027-06-01 10:00:00 +0200", now)?.soon).toBe(false);
  expect(endText("2026-12-01 00:00:00 UTC", now)?.text).toBe("ended");
  expect(endText(null)).toBeNull();
  expect(rightsText({ kind: "token", scopes: ["repo", "gist"] })).toBe("repo, gist");
  expect(rightsText({ kind: "token", scopes: null })).toContain("set on GitHub");
});
