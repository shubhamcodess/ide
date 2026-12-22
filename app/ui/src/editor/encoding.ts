/**
 * The encoding of a file: shown, read with another, converted (ADR-0054).
 * The daemon finds it and keeps it; text is Unicode everywhere here.
 */
import { notify } from "../core/notify";
import { match, openPicker, type PickItem } from "../core/palette";
import { call } from "../core/rpc";
import type { Encoding } from "./doc";
import { abs, type FileAt, type FileInfo, fileInfo } from "./fileActions";
import { encodings, openEditors } from "./state";

/** Name for the daemon, name for people, what it is for. */
const ALL: [id: string, label: string, what: string][] = [
  ["UTF-8", "UTF-8", "every language; what most tools expect"],
  ["UTF-8 BOM", "UTF-8 with BOM", "some Windows tools need the mark"],
  ["UTF-16LE", "UTF-16 LE", "Windows"],
  ["UTF-16BE", "UTF-16 BE", ""],
  ["ISO-8859-1", "ISO-8859-1", "Western; .properties files before Java 9"],
  ["windows-1252", "Windows-1252", "Western, Windows"],
  ["ISO-8859-15", "ISO-8859-15", "Western with the euro sign"],
  ["ISO-8859-2", "ISO-8859-2", "Central European"],
  ["windows-1250", "Windows-1250", "Central European, Windows"],
  ["windows-1251", "Windows-1251", "Cyrillic, Windows"],
  ["KOI8-R", "KOI8-R", "Cyrillic"],
  ["ISO-8859-7", "ISO-8859-7", "Greek"],
  ["windows-1253", "Windows-1253", "Greek, Windows"],
  ["windows-1254", "Windows-1254", "Turkish, Windows"],
  ["windows-1255", "Windows-1255", "Hebrew, Windows"],
  ["windows-1256", "Windows-1256", "Arabic, Windows"],
  ["windows-874", "Windows-874", "Thai"],
  ["Shift_JIS", "Shift JIS", "Japanese"],
  ["EUC-JP", "EUC-JP", "Japanese"],
  ["GB18030", "GB18030", "Chinese, simplified"],
  ["GBK", "GBK", "Chinese, simplified"],
  ["Big5", "Big5", "Chinese, traditional"],
  ["EUC-KR", "EUC-KR", "Korean"],
];

/** UTF-16 nearly always has its mark, so only UTF-8 names it. */
const idOf = (e: Encoding) => (e.name === "UTF-8" && e.bom ? "UTF-8 BOM" : e.name);
export const encodingLabel = (e: Encoding) => {
  const id = idOf(e).toLowerCase();
  return ALL.find((x) => x[0].toLowerCase() === id)?.[1] ?? e.name;
};
const nameOf = (p: string) => p.split("/").pop() ?? p;
const text = (e: unknown) => (e instanceof Error ? e.message : String(e));

export async function pickEncoding(f: FileAt) {
  const now = encodings[abs(f)] ?? (await fileInfo(f)).encoding;
  if (!now) {
    notify({ kind: "info", text: `${nameOf(f.path)} is not a text file.` });
    return;
  }
  openPicker({
    title: `${nameOf(f.path)} is ${encodingLabel(now)}`,
    placeholder: "What to do with it",
    items: () => [
      {
        id: "read",
        label: "Open it with another encoding…",
        description: "when characters look wrong; the file stays as it is",
        run: () =>
          choose(f, now, `Open ${nameOf(f.path)} as`, (id) => void readAs(f, id), {
            id: "",
            label: "Find it out again",
            run: () => void readAs(f, ""),
          }),
      },
      {
        id: "convert",
        label: "Convert the file to another encoding…",
        description: "the text stays, its bytes change",
        run: () =>
          choose(f, now, `Convert ${nameOf(f.path)} to`, (id) => void convertEncoding(f, id)),
      },
    ],
  });
}

function choose(
  _f: FileAt,
  now: Encoding,
  title: string,
  then: (id: string) => void,
  more?: PickItem,
) {
  openPicker({
    title,
    placeholder: "Name or language, such as Cyrillic",
    asTyped: true,
    items: (q) => {
      const t = q.trim();
      const rows: PickItem[] = ALL.filter(([, label, what]) => match(t, `${label} ${what}`)).map(
        ([id, label, what]) => ({
          id,
          label,
          description: id === idOf(now) ? "now" : what,
          disabled: id === idOf(now),
          run: () => then(id),
        }),
      );
      return more && !t ? [more, ...rows] : rows;
    },
  });
}

export async function readAs(f: FileAt, id: string) {
  const name = nameOf(f.path);
  try {
    const ed = openEditors.get(abs(f));
    if (ed && ed.text() !== ed.savedText()) await ed.save();
    const r = await call<FileInfo>("file.set", { ...f, read_as: id });
    await ed?.reload();
    if (!r.encoding) return;
    const label = encodingLabel(r.encoding);
    if (r.broken)
      notify({
        kind: "error",
        text: `${name} is not all ${label}: what it could not read shows as �. It is not saved like this, so nothing is lost.`,
        actions: [{ label: "Find it out again", run: () => void readAs(f, "") }],
      });
    else notify({ kind: "success", text: `${name} is read as ${label}.` });
  } catch (e) {
    notify({ kind: "error", text: `${name} was not opened again: ${text(e)}` });
  }
}

export async function convertEncoding(f: FileAt, id: string) {
  const name = nameOf(f.path);
  try {
    const ed = openEditors.get(abs(f));
    const r = ed ? await ed.convert(id) : await call<FileInfo>("file.set", { ...f, encoding: id });
    if (r.encoding)
      notify({ kind: "success", text: `${name} is ${encodingLabel(r.encoding)} now.` });
  } catch (e) {
    notify({ kind: "error", text: `${name} was not converted: ${text(e)}` });
  }
}

/** Saving failed because of a character: the way out goes with the message. */
export function saveFailed(f: FileAt, message: string) {
  const lacks = /does not exist in/.test(message);
  notify({
    kind: "error",
    text: `Could not save ${f.path}: ${message}`,
    actions: lacks
      ? [{ label: "Convert to UTF-8", run: () => void convertEncoding(f, "UTF-8") }]
      : undefined,
  });
}
