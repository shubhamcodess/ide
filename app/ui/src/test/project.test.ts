import { describe, expect, it, test } from "vitest";
import { helps } from "../core/builds";
import {
  type Choice,
  changedLine,
  type Library,
  levelsFor,
  type Module,
  type Structure,
  troubles,
} from "../core/project";

const module = (name: string, release: number | null, more: Partial<Module> = {}): Module => ({
  ...{ name, dir: name, coords: null, packaging: null, file: `${name}/pom.xml`, holds: false },
  ...{ kotlin: false, sources: [], missing: [], output: "", test_output: "" },
  ...{ depends_on: [], dependencies: [] },
  level: release
    ? {
        release,
        file: "pom.xml",
        line: 3,
        by: "java.version",
        inherited: true,
        toolchain: false,
        outside: false,
      }
    : null,
  ...more,
});
const lib = (version: string, more: Partial<Library> = {}): Library => ({
  ...{ name: "a:b", version, jar: `/b-${version}.jar`, there: true, sources: false },
  ...{ modules: ["core"], tests: false },
  ...more,
});
const project = (modules: Module[], more: Partial<Structure> = {}): Structure => ({
  ...{ root: "/r", tool: "maven", wrapper: true, modules, libraries: [], status: "fresh" },
  notes: [],
  ...more,
});
const jdk = (major: number): Choice => ({
  requirement: { major: 17, file: "pom.xml" },
  jdk: {
    home: "/j",
    version: `${major}`,
    major,
    implementor: null,
    vendor: null,
    jre_only: false,
    sources: [],
  },
  fit: "exact",
});

describe("project structure", () => {
  it("finds nothing wrong with a sound project", () => {
    expect(troubles(project([module("core", 17)]), jdk(17))).toEqual([]);
  });
  it("says when the JDK is missing or too old", () => {
    const p = project([module("core", 21)]);
    expect(troubles(p, { ...jdk(17), jdk: null })[0]?.text).toBe("No JDK 17 on this computer");
    expect(troubles(p, jdk(17))[0]?.text).toBe("core asks for Java 21, the JDK is 17");
  });
  it("puts errors before warnings", () => {
    const p = project([module("app", 17, { depends_on: ["core"] }), module("core", 21)], {
      libraries: [
        lib("1"),
        lib("2", { modules: ["app"] }),
        lib("3", { name: "c:d", there: false }),
      ],
      status: "stale",
      wrapper: false,
    });
    const all = troubles(p, jdk(25));
    expect(all.map((t) => t.kind)).toEqual(["error", "error", "warning", "warning", "warning"]);
    expect(all.map((t) => t.text)).toContain("app (Java 17) uses core (Java 21)");
    expect(all.map((t) => t.text)).toContain("a:b is used in 2 versions: 1, 2");
  });
  it("offers levels with the present one among them, the newest first", () => {
    expect(levelsFor([{ major: 24 }], 16)).toEqual([25, 24, 21, 17, 16, 11, 8]);
  });
  it("knows the line that changed", () => {
    expect(changedLine("a\nb\nc", "a\nx\nc")).toBe(2);
  });
});

test("a failed look at the libraries is said with its cause, and helps", () => {
  const failed = {
    ...project([module("core", 17)], { libraries: null }),
    trouble: { reason: "The server “company” asks for a sign-in.", act: "sign_in" as const },
  };
  const t = troubles(failed, jdk(17));
  expect(t[0]).toMatchObject({ kind: "error", act: "help", about: failed.trouble.reason });
  expect(t.some((x) => x.text === "The libraries are not loaded")).toBe(false);
  expect(
    helps({ act: "sign_in", file: "/home/me/.m2/settings.xml" }, "/r", "maven").map((h) => h.label),
  ).toEqual(["Open settings.xml"]);
  expect(helps({ act: "sign_in" }, "/r", "maven")[0]?.label).toBe("Settings of the build tools");
  expect(helps({ reason: "a test failed" }, "/r", "gradle")).toEqual([]);
});
