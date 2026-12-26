import { describe, expect, it } from "vitest";
import { commands } from "../core/commands";
import type { MenuEntry } from "../core/menu";
import { menusNow } from "../core/menus";
import { allTools } from "./Dock";
import { accelerator, forShell, type Native } from "./MenuBar";

const flat = (list: MenuEntry[]): string[] =>
  list.flatMap((e) => (e === "-" ? [] : [e.command ?? "", ...flat(e.items ?? [])])).filter(Boolean);

describe("menus", () => {
  it("name commands that exist, each once in the bar", () => {
    const ids = new Set(commands().map((c) => c.id));
    const used = menusNow([]).flatMap((m) => flat(m.items));
    expect(used.filter((id) => !ids.has(id))).toEqual([]);
    expect(used.filter((id, i) => used.indexOf(id) !== i)).toEqual([]);
    expect(flat(allTools()).filter((id) => !ids.has(id))).toEqual([]);
  });

  it("have a place for nearly every command", () => {
    const used = new Set(menusNow(allTools()).flatMap((m) => flat(m.items)));
    // What belongs to one place on the screen, and has its menu there.
    const local =
      /^(files\.|workspace\.switch|ui\.open\.|ui\.search\.tab|(java|kotlin)\.server|(run|tests|debug|terminal)\.(show|toggle))/;
    const rest = commands()
      .map((c) => c.id)
      .filter((id) => !used.has(id) && !local.test(id));
    expect(rest).toEqual([]);
  });

  it("write keys as the system does, and none that would take a letter from the text", () => {
    expect(accelerator("mod+shift+o")).toBe("Super+Shift+O");
    expect(accelerator("mod+alt+arrowup")).toBe("Super+Alt+Up");
    expect(accelerator("f6")).toBe("F6");
    expect(accelerator("mod+,")).toBe("Super+,");
    for (const none of [undefined, "shift shift", "mod+k z", "backspace", "x"])
      expect(accelerator(none)).toBeUndefined();
  });

  it("go to the shell as data and come back as an id", () => {
    let ran = 0;
    const runs = new Map<string, () => void>();
    const out = forShell(
      [
        { label: "A", items: [{ label: "B", run: () => ran++ }, "-"] },
        { label: "C", command: "c", checked: true, disabled: true },
      ],
      runs,
    ) as Exclude<Native, "-">[];
    expect(out[0]?.items).toHaveLength(1);
    expect(out[1]).toMatchObject({ id: "c", checked: true, enabled: false });
    const b = out[0]?.items?.[0] as Exclude<Native, "-">;
    runs.get(b.id)?.();
    expect(ran).toBe(1);
  });
});
