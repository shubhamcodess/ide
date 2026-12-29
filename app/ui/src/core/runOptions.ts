/**
 * What can be switched on in a run setting besides the usual fields (its
 * "Modify options" menu), how settings stand in their list, and the templates
 * new ones begin with.
 */
import { createSignal } from "solid-js";
import type { Kind, Profile } from "./running";

/** The kinds a list and the templates tell apart. */
export type Sort = "main" | "spring_boot" | "tests" | "build";
export const sortOf = (k: Kind): Sort =>
  k === "spring_boot" || k === "tests" || k === "build" ? k : "main";
export const SORTS: { id: Sort; label: string; icon: "play" | "bean" | "flask" | "hammer" }[] = [
  { id: "spring_boot", label: "Spring Boot", icon: "bean" },
  { id: "main", label: "Application", icon: "play" },
  { id: "tests", label: "Tests", icon: "flask" },
  { id: "build", label: "Maven and Gradle", icon: "hammer" },
];

export type FieldId =
  "vm" | "active" | "port" | "cwd" | "env" | "before" | "method" | "cover" | "folder";
export type SwitchId = "test_classpath" | "provided" | "build_tool" | "dev_profile" | "quiet";

export interface RunOption {
  id: FieldId | SwitchId;
  /** A field that is shown or not, or a switch that shows as a chip. */
  as: "field" | "switch";
  label: string;
  /** On the chip. */
  chip?: string;
  about?: string;
  part: "Java" | "System" | "Tests" | "Start" | "List";
  kinds: Sort[];
}
const APPS: Sort[] = ["main", "spring_boot"];
const ALL: Sort[] = [...APPS, "tests", "build"];

export const RUN_OPTIONS: RunOption[] = [
  { id: "vm", as: "field", label: "VM options", part: "Java", kinds: [...APPS, "tests"] },
  {
    id: "provided",
    as: "switch",
    label: "Add “provided” libraries to the class path",
    chip: "With “provided” libraries",
    about: "Those that only the compiler sees otherwise",
    part: "Java",
    kinds: APPS,
  },
  {
    id: "test_classpath",
    as: "switch",
    label: "Add test classes to the class path",
    chip: "With test classes",
    part: "Java",
    kinds: APPS,
  },
  {
    id: "dev_profile",
    as: "switch",
    label: "Use less memory and start faster",
    chip: "Less memory, faster start",
    about: "Off: exactly as in production",
    part: "Java",
    kinds: APPS,
  },
  { id: "active", as: "field", label: "Active profiles", part: "Start", kinds: ["spring_boot"] },
  { id: "port", as: "field", label: "Port", part: "Start", kinds: APPS },
  { id: "cwd", as: "field", label: "Working directory", part: "System", kinds: APPS },
  { id: "env", as: "field", label: "Environment variables", part: "System", kinds: ALL },
  { id: "method", as: "field", label: "One method only", part: "Tests", kinds: ["tests"] },
  {
    id: "cover",
    as: "field",
    label: "Coverage of some classes only",
    part: "Tests",
    kinds: ["tests"],
  },
  { id: "before", as: "field", label: "Goals or tasks before it", part: "Start", kinds: APPS },
  {
    id: "build_tool",
    as: "switch",
    label: "Start through Maven or Gradle",
    chip: "Through the build tool",
    about: "Its plugins take part; needs more memory",
    part: "Start",
    kinds: APPS,
  },
  {
    id: "quiet",
    as: "switch",
    label: "Leave the run window as it is",
    chip: "Run window stays as it is",
    part: "Start",
    kinds: [...APPS, "build"],
  },
  { id: "folder", as: "field", label: "Folder in the list", part: "List", kinds: ALL },
];
export const optionsFor = (k: Kind) => RUN_OPTIONS.filter((o) => o.kinds.includes(sortOf(k)));
/** Fields that are there without being asked for. */
export const USUAL: Record<Sort, FieldId[]> = {
  main: ["env"],
  spring_boot: ["active", "env"],
  tests: ["env"],
  build: [],
};

export function isOn(p: Profile, id: SwitchId): boolean {
  if (id === "build_tool") return p.launch === "build_tool";
  return !!p[id];
}
/** The part of a run setting that a switch changes. */
export function switched(id: SwitchId, on: boolean): Partial<Profile> {
  if (id === "build_tool") return { launch: on ? "build_tool" : "direct" };
  return { [id]: on };
}

/** Settings of one kind, in their folders; both by name. */
export function shelves<T extends { name: string; folder?: string | null }>(
  list: T[],
): { folder: string; items: T[] }[] {
  const by = new Map<string, T[]>();
  for (const c of list) by.set(c.folder ?? "", [...(by.get(c.folder ?? "") ?? []), c]);
  return [...by]
    .sort(([a], [b]) => (a === "" ? 1 : b === "" ? -1 : a.localeCompare(b)))
    .map(([folder, items]) => ({
      folder,
      items: items.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true })),
    }));
}

// --------------------------------------------------------------- templates

/** What a template can say; the rest belongs to one setting alone. */
const KEPT = [
  "launch",
  "args",
  "vm_args",
  "env",
  "props",
  "dev_profile",
  "runtime",
  "compile",
  "cwd",
  "folder",
  "before",
  "test_classpath",
  "provided",
  "quiet",
  "cover",
] as const;
export type Template = Partial<Profile>;
export const TEMPLATES = "run.templates";
const [templates, setTemplates] = createSignal<Partial<Record<Sort, Template>>>({});

export { templates };
export function loadTemplates(v: unknown) {
  setTemplates(v && typeof v === "object" ? (v as Partial<Record<Sort, Template>>) : {});
}
export const templateOf = (p: Profile): Template =>
  Object.fromEntries(KEPT.filter((k) => p[k] !== undefined).map((k) => [k, p[k]]));
/** A new setting with what its template says. */
export const withTemplate = (p: Profile): Profile => {
  const t = templates()[sortOf(p.kind)];
  if (!t) return p;
  const said = Object.fromEntries(
    KEPT.filter((k) => t[k] !== undefined).map((k) => [k, structuredClone(t[k])]),
  );
  return { ...p, ...said };
};
