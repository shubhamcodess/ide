// Records the 60 orders once: `npm run trial:record`, then open the address it prints.
// It listens on this computer only, and what is said is written to .trial/said and nowhere else.
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { fileURLToPath } from "node:url";

const PORT = 5191;
const HERE = `127.0.0.1:${PORT}`;
const said = fileURLToPath(new URL("../../../.trial/said/", import.meta.url));
const { orders } = JSON.parse(readFileSync(new URL("orders.json", import.meta.url), "utf8"));
const list = orders.map(({ id, read }) => ({ id, read }));
const ids = new Set([...list.map((o) => o.id), "talk"]);
const name = (x) => (/^[a-z0-9]{1,20}$/.test(x ?? "") ? x : null);

createServer((req, res) => {
  const url = new URL(req.url ?? "/", `http://${HERE}`);
  const say = (code, body = "", type = "application/json") => {
    res.writeHead(code, { "content-type": type, "cache-control": "no-store" });
    res.end(body);
  };
  // Another page in the same browser cannot reach this.
  if (req.headers.host !== HERE || (req.headers.origin && req.headers.origin !== `http://${HERE}`)) return say(403);
  if (req.method === "GET" && url.pathname === "/")
    return say(200, readFileSync(new URL("record.html", import.meta.url)), "text/html; charset=utf-8");
  const who = name(url.searchParams.get("who"));
  const room = name(url.searchParams.get("room"));
  if (!who || !room) return say(400);
  const dir = `${said}${who}-${room}`;
  if (req.method === "GET" && url.pathname === "/orders") {
    let have = [];
    try {
      have = readdirSync(dir).map((f) => f.replace(/\.wav$/, ""));
    } catch {}
    return say(200, JSON.stringify({ orders: list, have }));
  }
  const id = url.searchParams.get("id") ?? "";
  if (req.method !== "POST" || url.pathname !== "/save" || !ids.has(id)) return say(404);
  const parts = [];
  let n = 0;
  req.on("data", (d) => {
    n += d.length;
    // An hour of talk is 115 MB.
    if (n > 130e6) req.destroy();
    else parts.push(d);
  });
  req.on("end", () => {
    const wav = Buffer.concat(parts);
    if (wav.subarray(0, 4).toString() !== "RIFF") return say(400);
    mkdirSync(dir, { recursive: true });
    writeFileSync(`${dir}/${id}.wav`, wav);
    say(200, "{}");
  });
}).listen(PORT, "127.0.0.1", () => console.log(`Open http://${HERE} in Chrome. Ctrl C ends it.`));
