import { describe, expect, it } from "vitest";
import { commandsIn } from "../core/agentRuns";

describe("commands of an answer", () => {
  it("knows a shell block, and a command without a language", () => {
    expect(commandsIn("ls -la\necho x\n", "bash")).toBe("ls -la\necho x");
    expect(commandsIn('open "/w/My art/logo.png"')).toBe('open "/w/My art/logo.png"');
    expect(commandsIn("# build\n./mvnw -q test")).toBe("# build\n./mvnw -q test");
    expect(commandsIn("JAVA_HOME=/x mvn test")).toBe("JAVA_HOME=/x mvn test");
  });
  it("takes only what was typed out of a transcript", () => {
    expect(commandsIn("$ git status\nOn branch main\n$ git \\\n  push\nok", "console")).toBe(
      "git status\ngit \\\n  push",
    );
    expect(commandsIn("On branch main\nnothing to commit", "console")).toBeNull();
  });
  it("leaves out code, output and what is for another system", () => {
    expect(commandsIn("SELECT 1", "sql")).toBeNull();
    expect(commandsIn("val x = 1", "kotlin")).toBeNull();
    expect(commandsIn("src/\n  App.java")).toBeNull();
    expect(commandsIn("go func() {\n}")).toBeNull();
    expect(commandsIn("Get-ChildItem", "powershell")).toBeNull();
    expect(commandsIn("Get-ChildItem", "powershell", true)).toBe("Get-ChildItem");
    expect(commandsIn("", "bash")).toBeNull();
  });
});
