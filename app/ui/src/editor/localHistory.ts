/**
 * Local history (ADR-0086): opening it, the rows it shows, and bringing back
 * a file, a folder or all of one action, as one change that can be undone.
 */

import { activate, openView, setViewProps, ws } from "../core/layout";
import { notify } from "../core/notify";
import { choosePlace, inShell, pickFile } from "../core/os";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { has } from "../core/wild";
import { applyEditSet, type Change, undoRefactoring } from "./apply";
import { unix } from "./doc";
import { openEditors, unsavedText, withWork } from "./state";

export interface Version {
  id: number;
  path: string;
  at: number;
  cause: string;
  action?: string;
  what?: string;
  /** The file was gone from then on. */
  gone: boolean;
  size: number;
}
export interface Label {
  id: number;
  path: string;
  at: number;
  name: string;
}
/** A version, several that belong together, or a label. */
export type Row =
  | { kind: "version"; id: string; at: number; v: Version; inside?: boolean }
  | { kind: "group"; id: string; at: number; of: Version[]; open: boolean }
  | { kind: "label"; id: string; at: number; label: Label };

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
export const nameOf = (p: string) => p.split("/").pop() ?? p;

/** Saves of one file so soon after each other are one row until it is opened. */
const TOGETHER = 5 * 60_000;

const CAUSE: Record<string, string> = {
  saved: "Saved",
  unsaved: "Typed, not saved",
  changed: "Changed by the app",
  created: "New file",
  deleted: "Deleted",
  moved: "Moved or renamed",
  restored: "Restored",
  outside: "Changed outside",
  before: "Before the change",
  opened: "When it was opened",
};
export const causeOf = (v: Version) =>
  v.gone ? "Deleted" : (v.what ?? CAUSE[v.cause] ?? "Changed");

/** Newest first; what belongs together is one row, with its versions under it when open. */
export function rowsOf(
  list: Version[],
  labels: Label[],
  file: boolean,
  open: ReadonlySet<string>,
): Row[] {
  const rows: Row[] = [];
  const same = (a: Version, b: Version) =>
    a.action || b.action
      ? a.action === b.action
      : file
        ? a.cause === "saved" && b.cause === "saved" && a.at - b.at < TOGETHER
        : a.cause === b.cause && a.at === b.at;
  for (let i = 0; i < list.length; ) {
    const first = list[i] as Version;
    let to = i + 1;
    while (to < list.length && same(list[to - 1] as Version, list[to] as Version)) to++;
    const of = list.slice(i, to);
    i = to;
    if (of.length === 1) {
      rows.push({ kind: "version", id: `v${first.id}`, at: first.at, v: first });
      continue;
    }
    // By its last one: more may come in front of it.
    const id = `g${first.action ?? of.at(-1)?.id}`;
    rows.push({ kind: "group", id, at: first.at, of, open: open.has(id) });
    if (open.has(id))
      rows.push(
        ...of.map((v): Row => ({ kind: "version", id: `v${v.id}`, at: v.at, v, inside: true })),
      );
  }
  for (const label of labels) {
    const at = rows.findIndex((r) => r.at <= label.at && !(r.kind === "version" && r.inside));
    const row: Row = { kind: "label", id: `l${label.id}`, at: label.at, label };
    if (at < 0) rows.push(row);
    else rows.splice(at, 0, row);
  }
  return rows;
}

/** `row.pick` is the row to stand on; `row.now` compares it with the file as it is now. */
export function openLocalHistory(
  path: string,
  dir = false,
  row: { pick?: string; now?: boolean } = {},
) {
  const at = path.replace(/\/$/, "");
  const props = {
    path: at,
    dir: dir ? "1" : "",
    title: `${nameOf(at)} (local history)`,
    pick: row.pick ?? "",
    now: row.now ? "1" : "",
  };
  const open = Object.values(ws()?.views ?? {}).find(
    (v) => v.type === "localhistory" && v.props?.path === at,
  );
  if (!open) return openView("localhistory", { props });
  setViewProps(open.id, props);
  activate(open.id);
}

/** The text of a version; null when the file was gone. */
export const textAt = (id: number) =>
  call<{ text: string | null }>("localhistory.version", { id }).then((r) =>
    r.text === null ? null : unix(r.text),
  );

/** A file as it is now, typed text included; null when it is not there. */
export async function textNow(path: string): Promise<string | null> {
  const open = openEditors.get(path)?.text() ?? unsavedText.get(path)?.text;
  if (open !== undefined) return open;
  const cut = path.lastIndexOf("/");
  try {
    const r = await call<{ text: string | null }>("file.read", {
      root: path.slice(0, cut) || "/",
      path: path.slice(cut + 1),
    });
    return r.text === null ? null : unix(r.text);
  } catch {
    return null;
  }
}

interface Back {
  path: string;
  /** Null: the file was not there. */
  id: number | null;
}

async function changesFor(list: Back[]) {
  const changes: Change[] = [];
  const expect: Record<string, string> = {};
  for (const b of list) {
    const [want, now] = await Promise.all([b.id === null ? null : textAt(b.id), textNow(b.path)]);
    if (want === now) continue;
    if (now !== null) expect[b.path] = now;
    if (want === null) changes.push({ kind: "delete", path: b.path });
    else {
      if (now === null) changes.push({ kind: "create", path: b.path });
      const lines = (now ?? "").split("\n");
      const end = { line: lines.length - 1, col: lines.at(-1)?.length ?? 0 };
      changes.push({
        kind: "text",
        path: b.path,
        edits: [{ range: { start: { line: 0, col: 0 }, end }, text: want }],
      });
    }
  }
  return { changes, expect };
}

/** Brings files to what they were; says what it did, with the way back. */
export async function bringBack(list: Back[], label: string, done: string): Promise<boolean> {
  try {
    const set = await withWork("Reading the versions…", changesFor(list));
    if (!set) return false;
    if (!set.changes.length) {
      notify({ kind: "info", text: "It is like that already." });
      return false;
    }
    const n = await applyEditSet({ changes: set.changes }, label, { expect: set.expect });
    // Several files: the change itself has said so.
    if (n === 1)
      notify({
        kind: "success",
        text: done,
        actions: [{ label: "Undo", run: () => void undoRefactoring() }],
      });
    return n > 0;
  } catch (e) {
    notify({ kind: "error", text: `${label}: nothing was changed: ${message(e)}` });
    return false;
  }
}

const files = (n: number) => `${n} ${n === 1 ? "file" : "files"}`;
const when = (at: number) =>
  new Date(at).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });

/** Asks first, as many files may change. */
function ask(title: string, list: Back[], label: string, done: string) {
  if (!list.length) {
    notify({ kind: "info", text: "It is like that already." });
    return;
  }
  const less = list.filter((b) => b.id === null).length;
  openPicker({
    title,
    placeholder: "One undo takes it back",
    items: () => [
      {
        id: "go",
        label: `Change ${files(list.length)}`,
        description: less ? `${files(less)} of them deleted, as they were not there yet` : "",
        run: () => void bringBack(list, label, done),
      },
      ...list.slice(0, 200).map((b) => ({
        id: b.path,
        label: nameOf(b.path),
        description: b.id === null ? "is deleted" : "comes back as it was",
        disabled: true,
        run: () => {},
      })),
    ],
  });
}

/** A folder, or a file, as it was at a time. */
export async function backTo(path: string, at: number) {
  try {
    const r = await call<{ files: Back[] }>("localhistory.at", { path, at });
    ask(
      `Bring ${nameOf(path)} back to ${when(at)}?`,
      r.files,
      "Back in time",
      `As it was on ${when(at)}.`,
    );
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}

/** All files of one action, as they were before it. */
export async function backBefore(action: string, what: string) {
  try {
    const r = await call<{ files: Back[] }>("localhistory.action", { action });
    ask(`Take back “${what}”?`, r.files, `Take back ${what}`, `“${what}” is taken back.`);
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}

/** Deleted files of a folder, to choose from. */
export async function restoreDeleted(path: string) {
  try {
    const r = await call<{ versions: Version[] }>("localhistory.deleted", { path });
    const list = r.versions;
    if (!list.length) {
      notify({ kind: "info", text: `No deleted files are known in ${nameOf(path)}.` });
      return;
    }
    const back = (some: Version[]) =>
      void bringBack(
        some.map((v) => ({ path: v.path, id: v.id })),
        "Restore deleted files",
        `${nameOf(some[0]?.path ?? "")} is back.`,
      );
    openPicker({
      title: `Deleted files in ${nameOf(path)}`,
      placeholder: "Filter",
      items: (q) => {
        const hits = list.filter((v) => has(v.path.toLowerCase(), q.trim().toLowerCase()));
        return [
          ...(hits.length > 1
            ? [
                {
                  id: "all",
                  label: `Restore all ${hits.length}`,
                  run: () => back(hits),
                },
              ]
            : []),
          ...hits.slice(0, 200).map((v) => ({
            id: String(v.id),
            label: nameOf(v.path),
            description: `${v.path
              .slice(path.length + 1)
              .split("/")
              .slice(0, -1)
              .join("/")}  ${when(v.at)}`,
            run: () => back([v]),
          })),
        ];
      },
    });
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}

/** Marks now, to come back to. */
export function putLabel(path: string, then?: () => void) {
  openPicker({
    title: `Label for ${nameOf(path)} as it is now`,
    placeholder: "Such as: before the upgrade",
    items: (q) => {
      const name = q.trim();
      return [
        {
          id: "put",
          label: name ? `Put the label “${name}”` : "Type a name",
          description: "its versions are kept until the label goes",
          disabled: !name,
          run: async () => {
            try {
              await call("localhistory.label", { path, name });
              notify({ kind: "success", text: `Label “${name}” is put.` });
              then?.();
            } catch (e) {
              notify({ kind: "error", text: message(e) });
            }
          },
        },
      ];
    },
  });
}

/** To one file, for another computer. */
export async function exportHistory(path: string) {
  if (!inShell()) {
    notify({ kind: "info", text: "Exporting needs the app window." });
    return;
  }
  const file = await choosePlace(`${nameOf(path)}-history.tar`);
  if (!file) return;
  try {
    const r = await withWork(
      "Exporting the history…",
      call<{ versions: number; files: number; left_out: string[] }>(
        "localhistory.export",
        { path, file },
        600_000,
      ),
    );
    if (!r) return;
    const left = r.left_out.length
      ? ` ${files(r.left_out.length)} that may hold secrets stayed here.`
      : "";
    notify({
      kind: "success",
      text: `${r.versions} versions of ${files(r.files)} exported.${left}`,
    });
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}

export async function importHistory(path: string, then?: () => void) {
  const file = await pickFile();
  if (file === undefined) notify({ kind: "info", text: "Importing needs the app window." });
  if (!file) return;
  try {
    const r = await withWork(
      "Importing the history…",
      call<{ versions: number }>("localhistory.import", { path, file }, 600_000),
    );
    if (r) notify({ kind: "success", text: `${r.versions} versions are new here.` });
    then?.();
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}
