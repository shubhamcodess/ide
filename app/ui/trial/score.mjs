// What the speech models and the rules make of the recordings: `npm run trial:score`.
// Everything happens on this computer. A model that is missing is fetched only after a yes.
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { createWriteStream, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline/promises";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { createServer } from "vite";

const { values: args } = parseArgs({
  options: {
    models: { type: "string", default: "parakeet,canary,qwen" },
    voice: { type: "string" },
    only: { type: "string" },
    help: { type: "boolean" },
  },
});
if (args.help) {
  console.log("npm run trial:score -- [--models parakeet,canary,qwen] [--only me-quiet] [--voice <folder of the app's speech models>]");
  process.exit(0);
}
const ui = fileURLToPath(new URL("..", import.meta.url));
const repo = resolve(ui, "../..");
const work = join(repo, ".trial");
const MODELS = {
  parakeet: { title: "Parakeet Unified 0.6B", id: "parakeet-unified-en" },
  canary: {
    title: "Canary-Qwen 2.5B", licence: "CC-BY-4.0", bytes: 1_737_575_808,
    file: "canary-qwen-2.5b-Q4_K_M.gguf",
    url: "https://huggingface.co/handy-computer/canary-qwen-2.5b-gguf/resolve/main/canary-qwen-2.5b-Q4_K_M.gguf",
  },
  qwen: {
    title: "Qwen3-ASR 1.7B", licence: "Apache-2.0", bytes: 1_319_830_496,
    file: "Qwen3-ASR-1.7B-Q4_K_M.gguf",
    url: "https://huggingface.co/handy-computer/Qwen3-ASR-1.7B-gguf/resolve/main/Qwen3-ASR-1.7B-Q4_K_M.gguf",
  },
};
const stop = (why) => {
  console.error(why);
  process.exit(1);
};
const chosen = args.models.split(",").map((m) => (MODELS[m] ? m : stop(`There is no model "${m}". Choose from ${Object.keys(MODELS)}.`)));
const said = join(work, "said");
const sets = (existsSync(said) ? readdirSync(said) : []).filter((d) => !args.only || d === args.only);
if (!sets.length) stop("Nothing is recorded yet. Begin with npm run trial:record.");
const program = ["release", "debug"].map((p) => join(repo, "target", p, process.platform === "win32" ? "daemon.exe" : "daemon")).find(existsSync);
if (!program) stop("The daemon is not built: cargo build --release -p daemon");

/** The models the app has fetched already; else a folder of the trial's own. */
const id = /const ID: &str = "([^"]+)"/.exec(readFileSync(join(repo, "crates/core-product/src/lib.rs"), "utf8"))?.[1];
const data = { darwin: "Library/Application Support", win32: "AppData/Local" }[process.platform] ?? ".local/share";
const theirs = [args.voice, join(repo, ".dev-home/toolchains/voice"), join(homedir(), data, id ?? "", "toolchains/voice")]
  .find((d) => d && existsSync(join(d, "models/parakeet-unified-en/model.gguf")));
const home = join(work, "home");
mkdirSync(join(home, "toolchains"), { recursive: true });
const voice = join(home, "toolchains/voice");
if (theirs && !existsSync(voice)) symlinkSync(resolve(theirs), voice, "junction");
const more = join(work, "models");

const ask = async (q) => {
  if (!process.stdin.isTTY) return false;
  const rl = createInterface({ input: process.stdin, output: process.stdout });
  const a = await rl.question(`${q} [y/N] `);
  rl.close();
  return /^y(es)?$/i.test(a.trim());
};
const GB = (n) => `${(n / 1e9).toFixed(2)} GB`;

async function fetched(m) {
  const to = join(more, m.file);
  if (existsSync(to) && statSync(to).size === m.bytes) return to;
  if (!(await ask(`${m.title} is not here. Fetch ${GB(m.bytes)} from huggingface.co (licence ${m.licence}) into .trial/models?`))) return null;
  mkdirSync(more, { recursive: true });
  // The address itself tells the sum of the file, before it sends one on to it.
  const head = await fetch(m.url, { method: "HEAD", redirect: "manual" });
  const sum = head.headers.get("x-linked-etag")?.replace(/\W/g, "");
  const r = await fetch(m.url);
  if (!r.ok || !r.body) stop(`${m.title} did not come: ${r.status}`);
  const hash = createHash("sha256");
  const out = createWriteStream(`${to}.part`);
  let n = 0, shown = 0;
  for await (const c of r.body) {
    hash.update(c);
    n += c.length;
    if (!out.write(c)) await new Promise((d) => out.once("drain", d));
    if (n - shown > 5e7) process.stdout.write(`\r${GB((shown = n))} of ${GB(m.bytes)}`);
  }
  await new Promise((d) => out.end(d));
  const got = hash.digest("hex");
  console.log(`\nSHA-256 ${got}`);
  if (n !== m.bytes || !sum || got !== sum) {
    rmSync(`${to}.part`);
    stop(sum ? "It is not the file that was announced, and is thrown away." : "The sum of the file is not known, so it is thrown away.");
  }
  renameSync(`${to}.part`, to);
  return to;
}

/* ---------- the daemon ---------- */

const { files, orders } = JSON.parse(readFileSync(new URL("orders.json", import.meta.url), "utf8"));
// Not below this repository: what it ignores is not read into the index.
const project = realpathSync(mkdtempSync(join(tmpdir(), "voice-trial-")));
process.on("exit", () => rmSync(project, { recursive: true, force: true }));
for (const f of files) {
  mkdirSync(dirname(join(project, f)), { recursive: true });
  writeFileSync(join(project, f), "");
}
rmSync(join(home, "run/api.json"), { force: true });
const daemon = spawn(program, ["--home", home, "--memory-secrets"], { stdio: ["ignore", "ignore", "ignore"] });
process.on("exit", () => daemon.kill());
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
for (let i = 0; !existsSync(join(home, "run/api.json")); i++) i > 100 ? stop("The daemon does not start.") : await pause(100);
const ep = JSON.parse(readFileSync(join(home, "run/api.json"), "utf8"));
const ws = new WebSocket(ep.url);
await new Promise((r, no) => (ws.addEventListener("open", r), ws.addEventListener("error", no)));
const waits = new Map();
let next = 1;
ws.addEventListener("message", (e) => {
  const m = JSON.parse(String(e.data));
  const w = waits.get(m.id);
  waits.delete(m.id);
  if (w) m.error ? w[1](new Error(m.error.message)) : w[0](m.result);
});
const rpc = (method, params) =>
  new Promise((yes, no) => {
    waits.set(next, [yes, no]);
    ws.send(JSON.stringify({ jsonrpc: "2.0", id: next++, method, params }));
  });
await rpc("session.authenticate", { token: ep.token });
const call = (command, params = {}) => rpc("plugin.invoke", { command, params });
await call("index.add", { path: project });
for (let i = 0; ; i++) {
  const r = await call("search.files", { query: "", roots: [project], limit: 999 }).catch(() => null);
  if (r?.files.length === files.length) break;
  // Without the names the models would be judged on something else than the app.
  if (i > 100) stop("The names of the pretended project did not arrive.");
  await pause(100);
}

/* ---------- the same rules as in the window ---------- */

const vite = await createServer({ root: ui, configFile: false, server: { middlewareMode: true, hmr: false, ws: false }, appType: "custom", logLevel: "error", optimizeDeps: { noDiscovery: true } });
const { parse, due, PAUSE_MS } = await vite.ssrLoadModule("/src/core/steerRules.ts");
const { Pretend } = await vite.ssrLoadModule("/src/test/steerPretend.ts");
const EXPECTS = ["files panel", "agent panel", "microphone", "expand", "collapse", "scroll", "line"];

function sound(file) {
  const wav = readFileSync(file);
  let at = 12;
  while (at + 8 < wav.length && wav.toString("latin1", at, at + 4) !== "data") at += 8 + wav.readUInt32LE(at + 4);
  return wav.subarray(at + 8);
}
const MS = 32; // bytes
/**
 * As the window does it: a fifth of a second or more at a time, one question after the other.
 * The clock is that of the speaker, plus what the model took, so nothing has to be waited for.
 */
async function listen(pcm, window, talk = false) {
  const { id } = await call("voice.open", { roots: [project], expects: EXPECTS });
  const silence = Buffer.alloc(1500 * MS);
  const all = Buffer.concat([pcm, silence]);
  const whole = Math.floor(all.length / MS);
  let clock = 0, sent = 0, fresh = false;
  const out = { heard: [], done: [], lost: [], late: [] };
  while (sent < whole) {
    clock = Math.max(clock, sent + 200);
    const upTo = Math.min(whole, Math.floor(clock));
    const begun = performance.now();
    const r = await call("voice.hear", { id, pcm: all.subarray(sent * MS, upTo * MS).toString("base64"), end: false, fresh });
    clock += performance.now() - begun;
    sent = upTo;
    fresh = false;
    const over = sent >= whole;
    if (!r.text.trim() || (r.quiet_ms < PAUSE_MS && !over)) continue;
    if (!due(parse(r.text, window.seen()), r.quiet_ms, over)) continue;
    const did = window.say(r.text);
    out.heard.push(r.text);
    out.done.push(...did.done);
    out.lost.push(...did.lost);
    if (did.done.length) out.late.push(clock - (sent - r.quiet_ms));
    if (talk && did.done.length) window = new Pretend(files);
    fresh = true;
  }
  await call("voice.hear", { id, pcm: "", end: true });
  return out;
}

/* ---------- counting ---------- */

const at = (list, q) => (list.length ? [...list].sort((a, b) => a - b)[Math.min(list.length - 1, Math.floor(q * list.length))] : NaN);
const report = [`# The voice trial, ${new Date().toLocaleString()}`, ""];
const tell = (line = "") => (console.log(line), report.push(line));
for (const m of chosen) {
  const model = MODELS[m];
  let path = model.id;
  if (m === "parakeet") {
    let s = await call("voice.state");
    const p = s.packs.find((x) => x.id === model.id);
    if (p.missing) {
      if (!(await ask(`${model.title} is not here. Fetch ${GB(p.missing)} from ${p.from} (${p.licence})?`))) {
        tell(`${model.title}: left out, as it is not on this computer.`);
        continue;
      }
      await call("voice.get", { id: model.id });
      do {
        await pause(500);
        s = await call("voice.state");
        process.stdout.write(`\r${GB(s.getting.done)} of ${GB(s.getting.total)}`);
      } while (!s.getting.over);
      console.log();
      if (s.getting.error) stop(s.getting.error);
    }
  } else path = await fetched(model);
  if (!path) {
    tell(`${model.title}: left out, as it is not on this computer.`);
    continue;
  }
  await rpc("settings.set", { key: "voice.listen.model", value: path });
  const s = await call("voice.state");
  if (!s.listen.ready) {
    tell(`${model.title}: left out. ${s.listen.trouble}`);
    continue;
  }
  for (const set of sets) {
    const count = { right: 0, wrong: 0, not: 0 };
    const late = [], bad = [], lost = [];
    let sends = 0, trouble = "";
    for (const o of orders) {
      const file = join(said, set, `${o.id}.wav`);
      if (!existsSync(file)) continue;
      let r;
      try {
        r = await listen(sound(file), new Pretend(files, o.at));
      } catch (e) {
        trouble = e.message;
        break;
      }
      // "none" and "ask 2" change nothing in the window.
      const did = r.done.filter((d) => !/^(none|ask)/.test(d));
      const same = JSON.stringify(did) === JSON.stringify(o.want);
      const partly = did.every((d, i) => d === o.want[i]);
      const what = same ? "right" : partly ? "not" : "wrong";
      count[what]++;
      if (did.includes("send") && !o.want.includes("send")) sends++;
      if (same) late.push(r.late.at(-1));
      const heard = r.heard.join(" | ") || "(nothing)";
      if (what === "wrong") bad.push(`- ${o.id} read "${o.read}", heard "${heard}", did: ${did.join(", ")}`);
      if (what === "not") lost.push(`- ${o.id} read "${o.read}", heard "${heard}"${r.done.some((d) => d.startsWith("ask")) ? ", asked which one" : ""}`);
    }
    const n = count.right + count.wrong + count.not;
    tell(`## ${model.title}, ${set}`);
    tell();
    if (trouble) tell(`It stopped: ${trouble}`);
    if (n) {
      const pc = (x) => `${((100 * x) / n).toFixed(1)} %`;
      const half = at(late, 0.5), most = at(late, 0.95);
      tell(`- Right: ${count.right} of ${n} (${pc(count.right)}); wanted 95 %`);
      tell(`- Wrong: ${count.wrong} (${pc(count.wrong)}); wanted under 1 %`);
      tell(`- Not understood, so nothing or only the first steps done: ${count.not} (${pc(count.not)})`);
      tell(`- From the last word to the action: half within ${Math.round(half)} ms (wanted 500), 95 % within ${Math.round(most)} ms (wanted 1000)`);
      tell(`- Sent by mistake: ${sends}; wanted 0`);
      const ok = n === orders.length && count.right / n >= 0.95 && count.wrong / n < 0.01 && half <= 500 && most <= 1000 && !sends;
      tell(`- Passes: ${n < orders.length ? `not all ${orders.length} are recorded` : ok ? "yes" : "no"}`);
      if (bad.length) tell(`\nDone wrongly:\n${bad.join("\n")}`);
      if (lost.length) tell(`\nNo rule understood these; an AI model could only help with them:\n${lost.join("\n")}`);
    }
    const talk = join(said, set, "talk.wav");
    if (existsSync(talk) && !trouble) {
      const pcm = sound(talk);
      const r = await listen(pcm, new Pretend(files), true);
      const did = r.done.filter((d) => !/^(none|ask)/.test(d));
      tell(`\nOrdinary talk, ${(pcm.length / MS / 60_000).toFixed(1)} minutes: it acted ${did.length} times${did.length ? ` (${did.join(", ")})` : ""}`);
    }
    tell();
  }
}
const file = join(work, `result-${new Date().toISOString().slice(0, 16).replace(":", "")}.md`);
writeFileSync(file, `${report.join("\n")}\n`);
console.log(`Kept in ${file}`);
await vite.close();
ws.close();
process.exit(0);
