/** Saving many rows to a file while one goes on: what runs is in the status line. */
import { setOthers } from "./background";
import { ask, type Conn, many, plainly } from "./db";
import type { Given } from "./dbDraft";
import type { Form } from "./dbSql";
import { notify } from "./notify";
import { choosePlace, keepFile, showFile } from "./os";
import { call } from "./rpc";

interface Export {
  id: number;
  conn: string;
  name: string;
  to: string;
  rows: number;
  state: "runs" | "done" | "failed" | "stopped";
  file: string;
  why: string | null;
  ms: number;
}

/** Those that this window began; another one says how its own ended. */
const mine = new Set<number>();
let watching = false;

const forgetOne = (id: number) => {
  mine.delete(id);
  return call("db.export.stop", { export: id }).catch(() => {});
};
async function ended(e: Export) {
  mine.delete(e.id);
  if (e.state === "stopped") {
    notify({ kind: "info", text: `Stopped saving ${e.name}. No file was written.` });
  } else if (e.state === "failed") {
    notify({ kind: "error", text: `${e.name} was not saved. ${plainly(e.why ?? "").text}` });
  } else {
    try {
      await keepFile(e.file, e.to);
      notify({
        kind: "success",
        text: `${many(e.rows, "row")} saved to ${e.to}.`,
        actions: [{ label: "Show the file", run: () => void showFile(e.to) }],
      });
    } catch (x) {
      notify({ kind: "error", text: `${e.name}: ${x instanceof Error ? x.message : String(x)}` });
    }
  }
  await forgetOne(e.id);
}
async function watch() {
  if (watching) return;
  watching = true;
  try {
    while (mine.size) {
      const known = [...mine];
      const { exports } = await call<{ exports: Export[] }>("db.exports");
      const own = exports.filter((e) => mine.has(e.id));
      setOthers(
        own
          .filter((e) => e.state === "runs")
          .map((e) => ({
            id: `export-${e.id}`,
            text: "Saving",
            project: `${e.name}${e.rows ? `, ${many(e.rows, "row")}` : ""}`,
            since: Date.now() - e.ms,
            stop: () => void call("db.export.stop", { export: e.id }).catch(() => {}),
          })),
      );
      for (const e of own) if (e.state !== "runs") await ended(e);
      // The daemon was started anew: what it did is gone.
      for (const id of known) if (!exports.some((e) => e.id === id)) mine.delete(id);
      await new Promise((r) => setTimeout(r, 600));
    }
  } catch (e) {
    mine.clear();
    notify({ kind: "error", text: `The export was lost: ${plainly(e).text}` });
  } finally {
    watching = false;
    setOthers([]);
  }
}

/** Asks for a place and begins; in the app only, as a page alone cannot say where. */
export async function saveAll(
  c: Pick<Conn, "id">,
  q: { sql: string; values: Record<string, Given>; form: Form; file: string; into: string },
) {
  const to = await choosePlace(q.file);
  if (!to) return;
  try {
    const name = to.split(/[\\/]/).pop() ?? q.file;
    const r = await ask<{ export: number }>(c.id, "db.export", { ...q, name, to });
    mine.add(r.export);
    void watch();
  } catch (e) {
    notify({ kind: "error", text: plainly(e).text });
  }
}
