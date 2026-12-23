import { describe, expect, it } from "vitest";
import { plain } from "./pulls";

describe("plain", () => {
  it("says a keychain fault without its internals", () => {
    expect(plain("keychain error for `a/b`: User canceled")).toContain("from the keychain");
    expect(plain("Sign in first.")).toBe("Sign in first.");
  });
});
