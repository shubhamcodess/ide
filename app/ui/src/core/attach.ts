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
