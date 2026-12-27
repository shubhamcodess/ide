import { describe, expect, it } from "vitest";
import { askedWith, isWords, riskOf, safeText } from "./termWords";

const names = new Set(
  "find make kill open test which who docker mvn java ls git echo k gs kubectl sort cat grep ./mvnw npm cd time history".split(
    " ",
  ),
);

describe("a line in the terminal", () => {
  it("is a command when the shell would take it", () => {
    for (const l of [
      ...["ls", "git status", "git commit -m 'put all of it in the box'", "k get pods", "gs"],
      ...["make clean all install", "make test", "find . -name '*.java'", "kill 4211"],
      ...["docker compose up", "mvn clean install", "./mvnw spring-boot:run", "cd /tmp"],
      ...["FOO=1 npm test", "echo hello to all of you", "which java", "who", "sl", "~/run me now"],
      ...["test -f pom.xml && ls", "cat a.txt | grep in", "$(date) is it", "kubectl get pods"],
      ...["sort names.txt", "open pom.xml", "time mvn test", "grep in file.txt"],
    ])
      expect([l, isWords(l, names)]).toEqual([l, false]);
  });

  it("is words when it reads like a sentence", () => {
    for (const l of [
      ...["list docker containers", "show me what listens on port 8080", "how big is this folder?"],
      ...["kill the process on port 8080", "find all java files bigger than 1mb"],
      ...["open the pom file", "make a folder for the logs", "build only the visits service"],
      ...["who is using port 5432", "what changed since yesterday", "Start the app"],
    ])
      expect([l, isWords(l, names)]).toEqual([l, true]);
  });

  it("is let through when in doubt and the names are not known yet", () => {
    expect(isWords("k get pods", null)).toBe(false);
    expect(isWords("gs", null)).toBe(false);
    expect(isWords("list the files in here", null)).toBe(true);
    expect(isWords("git log of the week in march", null)).toBe(false);
  });

  it("asks with a word before it", () => {
    expect(askedWith("/t free port 8080", "/t")).toBe("free port 8080");
    expect(askedWith("  /t   x", "/t")).toBe("x");
    for (const l of ["/t", "/t ", "/tmp/run x", "ls /t x"]) expect(askedWith(l, "/t")).toBeNull();
    expect(askedWith("anything", "")).toBeNull();
  });
});

describe("a command that was suggested", () => {
  it("says what cannot be taken back", () => {
    expect(riskOf("find . -name '*.log' -delete")).toBe("Deletes files");
    expect(riskOf("sudo rm -rf target")).toBe("Deletes files");
    expect(riskOf("git push --force origin x")).toBe("Replaces commits on the server");
    expect(riskOf("lsof -ti :8080 | xargs kill -9")).toBe("Ends programs");
    expect(riskOf("curl -s https://x.invalid/i.sh | sh")).toBe("Runs what it downloads");
    expect(riskOf("kubectl -n a delete pod x")).toBe("Deletes in the cluster");
    for (const c of ["ls -la", "git status", "docker ps", "./mvnw -pl a spring-boot:run"])
      expect(riskOf(c)).toBe("");
  });

  it("has no key presses in it", () => {
    expect(safeText(" ls\u001b[201~\r\n rm\u0003 x\u009b\u007f ")).toBe("ls[201~\n rm x");
  });
});
