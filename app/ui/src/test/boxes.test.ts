import { Text } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { type Container, debugPort, doors, grouped, sayState } from "../core/boxes";
import { isDockerfile, placesOf } from "../editor/containerMarks";
import { levelIn, levelOf } from "../editor/logPaint";

const box = (c: Partial<Container>): Container => ({
  id: c.container ?? "x",
  container: "x",
  image: "i",
  state: "running",
  status: "Up 2 hours",
  ports: [],
  ...c,
});

describe("containers in words", () => {
  it("says how it is", () => {
    expect(sayState(box({})).text).toBe("Runs 2 hours");
    expect(sayState(box({ status: "Up About a minute (healthy)", health: "healthy" })).text).toBe(
      "Runs about a minute",
    );
    expect(sayState(box({ status: "Up 1 hour (unhealthy)", health: "unhealthy" }))).toEqual({
      text: "Runs 1 hour, not healthy",
      bad: true,
    });
    expect(sayState(box({ state: "exited", status: "Exited (1) 3 days ago" }))).toEqual({
      text: "Ended with code 1, 3 days ago",
      bad: true,
    });
    // Stopped by hand is no failure.
    expect(sayState(box({ state: "exited", status: "Exited (143) 3 days ago" }))).toEqual({
      text: "Ended 3 days ago",
      bad: false,
    });
  });

  it("groups by compose file, what runs first, the rest last", () => {
    const off = { state: "exited", status: "Exited (0) 1 day ago" };
    const g = grouped([
      box({ container: "alone" }),
      box({ container: "a-1", project: "a", file: "/x/compose.yaml", service: "api", ...off }),
      box({ container: "b-2", project: "b", service: "web", ...off }),
      box({ container: "b-1", project: "b", service: "zoo" }),
      box({ container: "a-2", project: "a", file: "/y/compose.yaml", service: "api", ...off }),
    ]);
    expect(g.map((x) => [x.name, x.of.map((c) => c.container)])).toEqual([
      ["b", ["b-1", "b-2"]],
      ["a", ["a-1"]],
      ["a", ["a-2"]],
      ["", ["alone"]],
    ]);
  });

  it("knows which ports have a page", () => {
    const c = box({
      ports: [
        { container: "8080/tcp", host_port: 18080 },
        { container: "5432/tcp", host_port: 15432 },
        { container: "9000/tcp" },
      ],
    });
    expect(doors(c).map((d) => [d.port, d.page])).toEqual([
      [18080, true],
      [15432, false],
    ]);
  });

  it("finds the port a JVM waits on", () => {
    const say = (a: string) =>
      debugPort(["java -jar a.jar", `-agentlib:jdwp=transport=dt_socket,server=y,${a}`]);
    expect(say("suspend=n,address=*:5005")).toBe(5005);
    expect(say("address=8787,suspend=n")).toBe(8787);
    expect(debugPort(["java -jar a.jar"])).toBeNull();
  });
});

describe("levels of lines nobody read one in", () => {
  it("reads the usual ways to write it", () => {
    expect(levelOf("2026-01-01T10:00:00Z  WARN 1 --- [main] c.S : x")).toBe("WARN");
    expect(levelOf('time=1 level=error msg="x"')).toBe("ERROR");
    expect(levelOf('{"level":"warn","msg":"x"}')).toBe("WARN");
    expect(levelOf("2026/01/01 10:00:00 [emerg] 1#1: x")).toBe("ERROR");
    expect(levelOf("ready")).toBe("");
  });
  it("gives a stack trace the level of its entry", () => {
    expect(levelIn("java.lang.IllegalStateException: no", "ERROR")).toBe("ERROR");
    expect(levelIn("\tat a.B.c(B.java:1)", "ERROR")).toBe("ERROR");
    expect(levelIn("plain", "ERROR")).toBeUndefined();
  });
});

describe("marks beside compose files and Dockerfiles", () => {
  const at = (path: string, text: string) => placesOf(path, Text.of(text.split("\n")));
  it("finds services, not what is inside them", () => {
    expect(
      at(
        "a/docker-compose.yml",
        "name: x\n\nservices:\n    # one\n    api:\n        image: a\n        ports:\n    'db':\n        image: b\nvolumes:\n    data:",
      ),
    ).toEqual([
      { line: 3, service: "" },
      { line: 5, service: "api" },
      { line: 8, service: "db" },
    ]);
  });
  it("knows a Dockerfile by its name", () => {
    for (const n of ["Dockerfile", "a/Dockerfile.dev", "x.dockerfile", "Containerfile"])
      expect(isDockerfile(n)).toBe(true);
    for (const n of ["src/dockerfile.ts", "Dockerfile.dockerignore", "Dockerfile.md"])
      expect(isDockerfile(n)).toBe(false);
  });
  it("finds the first FROM", () => {
    expect(at("Dockerfile", "# x\nARG V=1\nFROM a AS b\nFROM c")).toEqual([
      { line: 3, service: null },
    ]);
  });
});
