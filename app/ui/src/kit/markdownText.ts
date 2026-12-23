/** Markdown as people write it on a server, read into plain data: no HTML ever comes out of it. */
export type Block =
  | { kind: "code" | "para" | "quote"; text: string }
  | { kind: "head"; text: string; level: number }
  | { kind: "item"; text: string; depth: number; mark: string; done?: boolean }
  | { kind: "line" };

const START = /^\s*(```|~~~|#{1,6}\s|>|[-*+]\s|\d{1,3}[.)]\s|([-*_])(\s*\2){2,}\s*$)/;

export function blocks(md: string): Block[] {
  const out: Block[] = [];
  // Templates speak to the author in comments; nobody else is meant to see them.
  const lines = md
    .replace(/\r\n?/g, "\n")
    .replace(/<!--[\s\S]*?(-->|$)/g, "")
    .split("\n");
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    const fence = line.match(/^\s*(```+|~~~+)/)?.[1];
    if (fence) {
      const body: string[] = [];
      while (++i < lines.length && !(lines[i] ?? "").trim().startsWith(fence))
        body.push(lines[i] ?? "");
      out.push({ kind: "code", text: body.join("\n") });
      continue;
    }
    const text = clean(line);
    if (!text) continue;
    const head = text.match(/^(#{1,6})\s+(.*?)\s*#*$/);
    const item = line.match(/^(\s*)([-*+]|\d{1,3}[.)])\s+(?:\[([ xX])\]\s+)?(.*)$/);
    if (/^([-*_])(\s*\1){2,}$/.test(text)) out.push({ kind: "line" });
    else if (head) out.push({ kind: "head", level: head[1]?.length ?? 1, text: head[2] ?? "" });
    else if (item) {
      const said = [clean(item[4] ?? "")];
      while (next(lines[i + 1])) said.push(clean(lines[++i] ?? ""));
      out.push({
        kind: "item",
        depth: Math.min(4, Math.floor((item[1] ?? "").replace(/\t/g, "  ").length / 2)),
        mark: /\d/.test(item[2] ?? "") ? (item[2] ?? "") : "•",
        text: said.join(" "),
        ...(item[3] === undefined ? {} : { done: item[3] !== " " }),
      });
    } else if (text.startsWith(">")) {
      const said = [text.replace(/^>\s?/, "")];
      while ((lines[i + 1] ?? "").trim().startsWith(">"))
        said.push(clean(lines[++i] ?? "").replace(/^>\s?/, ""));
      out.push({ kind: "quote", text: said.join("\n") });
    } else if (text.startsWith("|")) {
      // A table keeps its columns as they were typed.
      const rows = [line];
      while ((lines[i + 1] ?? "").trim().startsWith("|")) rows.push(lines[++i] ?? "");
      out.push({ kind: "code", text: rows.join("\n") });
    } else {
      const said = [text];
      while (next(lines[i + 1])) said.push(clean(lines[++i] ?? ""));
      out.push({ kind: "para", text: said.join("\n") });
    }
  }
  return out;
}

const next = (l: string | undefined) => !!l?.trim() && !START.test(l) && !l.trim().startsWith("|");
const clean = (l: string) => l.replace(/<\/?[a-zA-Z][^>\n]*>/g, "").trim();

export type Piece =
  | { kind: "text" | "code" | "bold" | "soft"; text: string }
  | { kind: "link"; text: string; url: string };

const PIECE =
  /`([^`\n]+)`|!?\[([^\]\n]*)\]\((https?:\/\/[^\s)]+)[^)\n]*\)|\*\*([^*\n]+)\*\*|(?<![\w*])[*_]([^*_\n]+)[*_](?![\w*])|(https?:\/\/[^\s<>)\]]*[^\s<>)\].,;:!?])/g;

export function pieces(text: string): Piece[] {
  const out: Piece[] = [];
  let at = 0;
  for (const m of text.matchAll(PIECE)) {
    if (m.index > at) out.push({ kind: "text", text: text.slice(at, m.index) });
    at = m.index + m[0].length;
    if (m[1]) out.push({ kind: "code", text: m[1] });
    else if (m[3]) out.push({ kind: "link", text: m[2] || "Picture", url: m[3] });
    else if (m[4]) out.push({ kind: "bold", text: m[4] });
    else if (m[5]) out.push({ kind: "soft", text: m[5] });
    else if (m[6]) out.push({ kind: "link", text: m[6], url: m[6] });
  }
  if (at < text.length) out.push({ kind: "text", text: text.slice(at) });
  return out;
}
