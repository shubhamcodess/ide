/** Files that go along with a question to an agent: pictures as pictures, the rest as text. */
import type { Picture, Piece } from "./agentText";
import { notify } from "./notify";

/** Longer sides are made smaller: a model sees no more, and the way there is narrow. */
const LONGEST = 1568;
const MOST_TEXT = 200_000;
/** Base64 letters of all pictures of one question. */
const MOST_PICTURES = 3_000_000;
const PICTURE = /^image\/(png|jpeg|gif|webp)$/;

/** Width and height that fit, in the same shape. */
export function fitInto(w: number, h: number, longest = LONGEST): [number, number] {
  const k = Math.min(1, longest / Math.max(w, h, 1));
  return [Math.max(1, Math.round(w * k)), Math.max(1, Math.round(h * k))];
}

async function base64(b: Blob): Promise<string> {
  const url = await new Promise<string>((ok, no) => {
    const r = new FileReader();
    r.onload = () => ok(String(r.result));
    r.onerror = () => no(r.error);
    r.readAsDataURL(b);
  });
  return url.slice(url.indexOf(",") + 1);
}
async function pictureOf(f: File): Promise<Picture> {
  const name = f.name || "Picture";
  const map = await createImageBitmap(f);
  const [w, h] = fitInto(map.width, map.height);
  if (w === map.width && f.size < 700_000) {
    map.close();
    return { name, mime: f.type, data: await base64(f) };
  }
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const c = canvas.getContext("2d");
  if (!c) throw new Error("no canvas");
  // What was clear is not black afterwards.
  c.fillStyle = "white";
  c.fillRect(0, 0, w, h);
  c.drawImage(map, 0, 0, w, h);
  map.close();
  const made = await new Promise<Blob | null>((ok) => canvas.toBlob(ok, "image/jpeg", 0.86));
  if (!made) throw new Error("no picture");
  return { name, mime: "image/jpeg", data: await base64(made) };
}

/** From here on a pasted text goes along as one piece, not as words in the box. */
const LONG_LINES = 15;
const LONG_LETTERS = 1500;
export const isLong = (text: string) =>
  text.length > LONG_LETTERS || text.trimEnd().split("\n", LONG_LINES + 1).length > LONG_LINES;

/** A pasted text as a piece, told apart from `had`; null when it is too much for a question. */
export function pastedPiece(raw: string, had: readonly Piece[]): Piece | null {
  const text = raw.replace(/\r\n?/g, "\n");
  if (text.length > MOST_TEXT) {
    notify({
      kind: "error",
      text: `Not added: ${Math.round(text.length / 1000).toLocaleString()},000 letters are too much for one question. Save it as a file in the project and name it with @, then the agent reads what it needs.`,
    });
    return null;
  }
  const no = 1 + Math.max(0, ...had.map((p) => (isPasted(p) ? Number(p.title.slice(12)) || 1 : 0)));
  return { title: no > 1 ? `Pasted text ${no}` : "Pasted text", text };
}
export const isPasted = (p: Piece) => !p.at && /^Pasted text( \d+)?$/.test(p.title);
/** "412 lines", or its letters where it is one long line. */
export function sizeOf(text: string): string {
  const lines = text.trimEnd().split("\n").length;
  return lines > 1 ? `${lines.toLocaleString()} lines` : `${text.length.toLocaleString()} letters`;
}

/** Reads files; says which of them cannot go along. `had`: letters of pictures already there. */
export async function readFiles(
  files: Iterable<File>,
  had = 0,
): Promise<{ pieces: Piece[]; pictures: Picture[] }> {
  const pieces: Piece[] = [];
  const pictures: Picture[] = [];
  const not: string[] = [];
  let size = had;
  for (const f of files) {
    try {
      if (PICTURE.test(f.type)) {
        const p = await pictureOf(f);
        size += p.data.length;
        if (size > MOST_PICTURES) not.push(`${f.name}: too many pictures at once`);
        else pictures.push(p);
      } else if (f.size > MOST_TEXT) not.push(`${f.name}: too large`);
      else {
        const text = await f.text();
        if (text.includes("\0")) not.push(`${f.name}: neither text nor a picture`);
        else pieces.push({ title: f.name, text });
      }
    } catch {
      not.push(`${f.name}: cannot be read`);
    }
  }
  if (not.length) notify({ kind: "error", text: `Not added. ${not.join(". ")}.` });
  return { pieces, pictures };
}
