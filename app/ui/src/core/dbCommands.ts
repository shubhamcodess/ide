/** Commands of the Database window. What they need comes with the window, not with the start. */
import { activeSurface } from "../editor/state";
import type { Command } from "./commands";
import { notify } from "./notify";
import { openPicker } from "./palette";

const db = () => import("./db");
const at = (tab: "tables" | "query" | "connections") => () => void db().then((d) => d.openDb(tab));

async function toTable() {
  const d = await db();
  try {
    if (!d.conns()) await d.refresh();
    const c = d.current();
    if (!c) return d.openDb("connections");
    if (!d.tables()[c.id]) await d.load(c.id);
    openPicker({
      title: `Tables of ${c.name}`,
      placeholder: "Name of a table",
      items: () =>
        (d.tables()[c.id] ?? []).map((t) => ({
          id: d.keyOf(t),
          label: t.name,
          description: t.schema ?? "",
          icon: "database" as const,
          run: () => d.openTable(t),
        })),
    });
  } catch (e) {
    notify({ kind: "error", text: d.plainly(e).text });
  }
}

/** The selected text of the editor, or the whole file when it is SQL. */
async function fromEditor() {
  const s = activeSurface();
  const text = s?.selectedText() || (s && /\.sql$/i.test(s.file) ? s.text() : "");
  if (!text.trim())
    return notify({ kind: "info", text: "Select a statement in the editor, or open a .sql file." });
  const d = await db();
  if (!d.conns()) await d.refresh().catch(() => {});
  const c = d.current();
  if (!c) {
    d.openDb("connections");
    return notify({ kind: "info", text: "Choose a database first, then try again." });
  }
  (await import("./dbDraft")).toQuery(c, text.trim());
}

const DB = "Database";
export const dbCommands: Command[] = [
  { id: "db.table", title: "Go to table", category: DB, run: () => void toTable() },
  {
    id: "db.entity",
    title: "Rows of an entity",
    category: DB,
    run: () =>
      void Promise.all([import("./dbEntity"), import("./kafka")]).then(([d, k]) =>
        d.pickEntity(k.roots()),
      ),
  },
  { id: "db.tables", title: "Tables", category: DB, run: at("tables") },
  { id: "db.query", title: "Query", category: DB, run: at("query") },
  {
    id: "db.fromEditor",
    title: "Take the SQL of the editor to the query pane",
    category: DB,
    run: () => void fromEditor(),
  },
  { id: "db.connections", title: "Connections", category: DB, run: at("connections") },
  {
    id: "db.add",
    title: "Write a connection by hand",
    category: DB,
    run: () => void import("../views/dbConnections").then((v) => v.editConn()),
  },
];
