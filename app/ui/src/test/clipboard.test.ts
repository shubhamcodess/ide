import { afterEach, expect, it, vi } from "vitest";
import { copyToClipboard, readClipboard } from "../core/os";

afterEach(() => {
  delete (window as { __TAURI__?: unknown }).__TAURI__;
});

it("the app copies through the shell, never through the page", async () => {
  const page = vi.fn(() => Promise.reject(new Error("NotAllowedError")));
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: page, readText: page },
  });
  const invoke = vi.fn(async (cmd: string) => (cmd === "paste_text" ? "kept" : null));
  (window as { __TAURI__?: unknown }).__TAURI__ = { core: { invoke } };
  await copyToClipboard("a");
  expect(invoke).toHaveBeenCalledWith("copy_text", { text: "a" });
  expect(await readClipboard()).toBe("kept");
  expect(page).not.toHaveBeenCalled();
});
