import { describe, expect, it } from "vitest";
import { withPieces } from "../core/agentText";
import { skillPiece, typedSkill } from "../core/skills";

describe("skills in the message box", () => {
  it("takes a typed name for a skill, unless the agent has such a command", () => {
    const names = ["release-notes", "review"];
    expect(typedSkill("/release-notes since v2", names, [])).toEqual({
      name: "release-notes",
      words: "since v2",
    });
    expect(typedSkill("/release-notes", names, [])?.words).toContain("release-notes");
    expect(typedSkill("/review", names, ["review"])).toBeNull();
    expect(typedSkill("/usr/bin is full", names, [])).toBeNull();
    expect(typedSkill("/unknown", names, [])).toBeNull();
  });
  it("keeps several, each once", () => {
    const two = withPieces([skillPiece("a")], [skillPiece("b")]);
    expect(two.map((p) => p.title)).toEqual(["a", "b"]);
    expect(withPieces(two, [skillPiece("a")])).toHaveLength(2);
  });
});
