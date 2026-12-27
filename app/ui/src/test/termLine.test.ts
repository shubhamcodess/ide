import { Terminal } from "@xterm/xterm";
import { describe, expect, it } from "vitest";
import { LineReader } from "../editor/termLine";

async function shell(prompt = "~/shop % ", cols = 40) {
  const term = new Terminal({ cols, rows: 10, allowProposedApi: true });
  const line = new LineReader(term);
  const says = (t: string) => new Promise<void>((done) => term.write(t, done));
  await says(prompt);
  /** Typed, and written back by the shell. */
  const type = async (t: string, echo = t) => {
    line.keys(t);
    await says(echo);
  };
  return { term, line, says, type };
}

describe("the line one types", () => {
  it("is what stands behind the prompt", async () => {
    const s = await shell();
    expect(s.line.read()).toBeNull();
    await s.type("list ");
    await s.type("the filez");
    await s.type("\u007f", "\b \b");
    await s.type("s");
    expect(s.line.read()).toBe("list the files");
    s.line.over();
    await s.says("\r\nout\r\n~/shop % ");
    await s.type("ls");
    expect(s.line.read()).toBe("ls");
  });

  it("is read when it came from the history, and over several rows", async () => {
    const s = await shell("$ ", 20);
    await s.type("\u001b[A", "show me the largest files in this folder");
    expect(s.line.read()).toBe("show me the largest files in this folder");
  });

  it("leaves out a grey suggestion and what stands at the right", async () => {
    const s = await shell();
    await s.type("show", "show\u001b[90m the log\u001b[39m\u001b[8D");
    expect(s.line.read()).toBe("show");
    const r = await shell();
    await r.type("free port", "free port\u001b[s\u001b[36G12:30\u001b[u");
    expect(r.line.read()).toBe("free port");
  });

  it("is whole with the cursor in the middle", async () => {
    const s = await shell();
    await s.type("list files");
    await s.type("\u001b[D", "\u001b[5D");
    expect(s.line.read()).toBe("list files");
  });

  it("goes on where it was when the terminal is shown again", async () => {
    const term = new Terminal({ cols: 20, rows: 10, allowProposedApi: true });
    const line = new LineReader(term, "/t the largest files");
    const says = (t: string) => new Promise<void>((done) => term.write(t, done));
    // The same words further up are not it.
    await says("~/shop % /t the largest files\r\nno\r\n~/shop % ");
    expect(line.read()).toBeNull();
    await says("/t the largest files ");
    expect(line.read()).toBe("/t the largest files");
    line.keys("here");
    // Not written back yet: known all the same.
    expect(line.read() ?? line.typed()).toBe("/t the largest files here");
    await says("here");
    expect(line.read()).toBe("/t the largest files here");
    line.over();
    await says("\r\n~/shop % ");
    line.keys("ls");
    await says("ls");
    expect(line.read()).toBe("ls");
  });

  it("is what was typed when the prompt came later", async () => {
    const s = await shell("");
    await s.type("list all");
    await s.says("\r\ndone\r\n$ list all");
    expect(s.line.read()).toBe("list all");
    // From then on the line is known, also after other keys.
    await s.type("\u0015", "\b \b".repeat(8));
    expect(s.line.read()).toBe("");
    await s.type("ls -S");
    expect(s.line.read()).toBe("ls -S");
  });

  it("is not told in a program that has the whole screen", async () => {
    const s = await shell();
    await s.type("x");
    await s.says("\u001b[?1049h:q the file");
    expect(s.line.read()).toBeNull();
  });
});
