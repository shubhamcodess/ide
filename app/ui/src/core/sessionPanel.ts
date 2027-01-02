/**
 * The session panel (U7j): what belongs to the session one is in, beside the
 * conversation while the code is away, and as tabs above it otherwise. It is
 * made of what every agent tells by ACP and of what this app knows itself.
 */
import { createSignal } from "solid-js";
import { remembered } from "../kit/Grip";
import { agentPrefs, saveAgentPref, workShown } from "./agentPrefs";
import { chosen } from "./agents";
import type { Did, Piece, Step } from "./agentText";
import { openContextMenu } from "./menu";

export const PARTS = [
  { id: "plan", title: "Tasks", icon: "check" },
  { id: "changes", title: "Changes", icon: "compare" },
  { id: "made", title: "Made", icon: "file" },
  { id: "running", title: "Running", icon: "play" },
  { id: "helpers", title: "Helpers", icon: "team" },
  { id: "memory", title: "Memory", icon: "bookmark" },
  { id: "place", title: "Project", icon: "branch" },
  { id: "context", title: "Context", icon: "layers" },
] as const;
export type PartId = (typeof PARTS)[number]["id"];

/** Narrower than this the sessions, the talk and the panel are too much for one row. */
const FITS = 1060;
const [wide, setWide] = createSignal(window.innerWidth >= FITS);
window.addEventListener("resize", () => setWide(window.innerWidth >= FITS));

const [panelOpen, setPanelOpen] = remembered("agents.panel", true);

export { panelOpen, setPanelOpen };
export const panelFits = () => wide() && !workShown();
export const panelShown = () => panelFits() && panelOpen();

export const partsOff = () => agentPrefs().panel_off.split(",").filter(Boolean);
export const switchPart = (id: PartId, on: boolean) =>
  saveAgentPref(
    "panel_off",
    (on ? partsOff().filter((x) => x !== id) : [...new Set([...partsOff(), id])]).join(","),
  );

export function choosePanelParts(by: HTMLElement) {
  const at = by.getBoundingClientRect();
  openContextMenu(
    at.right,
    at.bottom + 3,
    [
      { label: "Shown when there is something in it", heading: true },
      ...PARTS.map((p) => ({
        label: p.title,
        checked: !partsOff().includes(p.id),
        run: () => void switchPart(p.id, partsOff().includes(p.id)),
      })),
    ],
    { back: by },
  );
}

/** The tab that is open above the conversation of a session; "" for none. */
const [tabs, setTabs] = createSignal<Record<string, PartId | "">>({});
export const tabOf = (chat: string) => tabs()[chat] ?? "";
export const openTab = (chat: string, id: PartId | "") => setTabs({ ...tabs(), [chat]: id });
/** Whether the panel or an open tab shows this part, so the talk need not. */
export const shownAside = (chat: string, id: PartId) =>
  panelShown() ? chat === chosen() && !partsOff().includes(id) : tabOf(chat) === id;

/** One change or one document at full size, in place of the parts. */
export interface Large {
  chat: string;
  kind: "change" | "doc";
  path: string;
}
export const [large, setLarge] = createSignal<Large | undefined>();

export interface Helper {
  call: string;
  title: string;
  kind: string;
  state: "works" | "done" | "failed";
}
const word = (v: unknown) => (typeof v === "string" ? v : "");
/** Agents that the agent called itself: Claude Code, Copilot and others name them in the call. */
export function helpersIn(steps: readonly Step[], live: boolean): Helper[] {
  return steps.flatMap((s) => {
    const i = s.kind === "did" ? s.input : undefined;
    const kind = word(i?.subagent_type) || word(i?.agent_type) || word(i?.agent_name);
    if (s.kind !== "did" || !kind) return [];
    const over = s.status === "completed" || s.status === "failed";
    return [
      {
        call: s.call,
        title: word(i?.description) || word(i?.name) || s.title,
        kind,
        state: s.status === "failed" ? "failed" : over || !live ? "done" : "works",
      } as const,
    ];
  });
}
/** The files it read, the last one first. */
export const readIn = (steps: readonly Step[]): string[] => [
  ...new Set(
    steps
      .filter((s): s is Did => s.kind === "did" && s.tool === "read")
      .flatMap((s) => s.files.map((f) => f.path))
      .reverse(),
  ),
];
/** Skills that went along with a message, and those it took by itself. */
export function skillsIn(steps: readonly Step[]): string[] {
  const out = new Set<string>();
  for (const s of steps) {
    if (s.kind === "said")
      for (const p of (s.pieces ?? []) as Piece[]) if (p.at?.kind === "skill") out.add(p.title);
    if (s.kind === "did" && s.ours === "skill_read" && word(s.input?.name))
      out.add(word(s.input?.name));
  }
  return [...out];
}
const PAPER = /\.(md|mdx|txt|adoc|html?|svg|csv|tsv)$/i;
/** Documents it wrote that were not there before. */
export const papersIn = (steps: readonly Step[]): string[] => [
  ...new Set(
    steps.flatMap((s) =>
      s.kind === "did"
        ? s.out.flatMap((o) =>
            o.path && o.old == null && o.new != null && PAPER.test(o.path) ? [o.path] : [],
          )
        : [],
    ),
  ),
];
/** 32k, 1.2M: how much it can hold, as people say it. */
export const tokens = (n: number) =>
  n >= 1e6 ? `${+(n / 1e6).toFixed(1)}M` : n >= 1000 ? `${Math.round(n / 1000)}k` : `${n}`;
