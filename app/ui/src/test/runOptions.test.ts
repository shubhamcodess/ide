import { beforeEach, expect, test } from "vitest";
import type { Profile } from "../core/running";
import { profileFor } from "../core/running";
import {
  isOn,
  loadTemplates,
  optionsFor,
  shelves,
  switched,
  templateOf,
  withTemplate,
} from "../core/runOptions";
import { formOf, profileFrom } from "../views/runConfigs";

const app = (): Profile =>
  profileFor("/w/shop", {
    main: "com.shop.App",
    kind: "spring_boot",
    module: "app",
    file: "",
    line: 0,
    suggested_name: "shop",
  });
beforeEach(() => loadTemplates({}));

test("a form gives back the setting it was made from", () => {
  const p: Profile = {
    ...app(),
    args: ["--a=x y", "b"],
    vm_args: ["-Xmx1g"],
    before: [["generate-sources", "-Pdev"], ["package"]],
    cover: ["com.shop.*"],
    folder: "Local",
    cwd: "$MODULE_DIR$",
  };
  const back = profileFrom(formOf(p, "/shop"));
  expect(back).toMatchObject({
    args: p.args,
    vm_args: p.vm_args,
    before: p.before,
    cover: p.cover,
    folder: "Local",
    cwd: "$MODULE_DIR$",
    ports: [{ name: "http", own: true }],
  });
});

test("goals are kept for a build only, and a wrong port is said", () => {
  const f = formOf({ ...app(), kind: "build", ports: [] }, "");
  expect(profileFrom({ ...f, goals: 'clean install -Dx="a b"' }).goals).toEqual([
    "clean",
    "install",
    "-Dx=a b",
  ]);
  expect(profileFrom({ ...formOf(app(), ""), goals: "clean" }).goals).toEqual([]);
  expect(() => profileFrom({ ...formOf(app(), ""), port: "99999" })).toThrow(/1 to 65535/);
});

test("new settings begin with their template, others do not change", () => {
  const t = templateOf({ ...app(), vm_args: ["-Xmx1g"], quiet: true });
  expect(t).not.toHaveProperty("main");
  loadTemplates({ spring_boot: t });
  expect(app()).toMatchObject({ main: "com.shop.App", vm_args: ["-Xmx1g"], quiet: true });
  expect(withTemplate({ ...app(), kind: "tests", vm_args: [] }).vm_args).toEqual([]);
});

test("each kind has its own options, and a switch goes both ways", () => {
  const ids = (k: Profile["kind"]) => optionsFor(k).map((o) => o.id);
  expect(ids("build")).toEqual(["env", "quiet", "folder"]);
  expect(ids("tests")).toContain("cover");
  expect(ids("main")).not.toContain("active");
  const p = { ...app(), ...switched("build_tool", true) };
  expect(isOn(p, "build_tool")).toBe(true);
  expect(isOn({ ...p, ...switched("build_tool", false) }, "build_tool")).toBe(false);
});

test("folders come first, all by name", () => {
  const list = [
    { name: "b10" },
    { name: "b9" },
    { name: "a", folder: "Two" },
    { name: "c", folder: "One" },
  ];
  expect(shelves(list).map((s) => [s.folder, s.items.map((i) => i.name)])).toEqual([
    ["One", ["c"]],
    ["Two", ["a"]],
    ["", ["b9", "b10"]],
  ]);
});
