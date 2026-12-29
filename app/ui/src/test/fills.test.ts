import { expect, test } from "vitest";
import { sorted } from "../core/fills";

const groups = [
  {
    title: "Estimated usage by category",
    parts: [
      { name: "System prompt", tokens: 3000 },
      { name: "MCP tools (deferred)", tokens: 10_000 },
      { name: "Skills", tokens: 7000 },
      { name: "Messages", tokens: 5000 },
      { name: "Free space", tokens: 342_000 },
      { name: "Autocompact buffer", tokens: 33_000 },
    ],
  },
  {
    title: "MCP Tools",
    parts: [
      { name: "a", tokens: 1 },
      { name: "b", tokens: 2 },
    ],
  },
  { title: "Skills", parts: [{ name: "pdf", tokens: 150 }] },
];

test("what is in a session is told apart from what waits, each once", () => {
  const s = sorted({ at: 1, used: 15_000, text: "", groups: [...groups, ...groups] }, 20_000);
  expect(s.inside.map((r) => [r.name, r.tokens])).toEqual([
    ["Messages", 10_000],
    ["Skills", 7000],
    ["System prompt", 3000],
  ]);
  expect(s.buffer).toBe(33_000);
  expect(s.inside[1]?.of).toEqual([{ name: "pdf", tokens: 150 }]);
  expect(s.waiting).toEqual([
    {
      name: "MCP tools",
      tokens: 10_000,
      of: [
        { name: "b", tokens: 2 },
        { name: "a", tokens: 1 },
      ],
    },
  ]);
  expect(s.more).toEqual([]);
  expect(s.limit).toBe(357_000);
});

test("an answer without free space has no limit, and a list of its own stays", () => {
  const s = sorted({
    at: 1,
    text: "",
    groups: [
      { title: "", parts: [{ name: "Messages", tokens: 5 }] },
      { title: "Files", parts: [{ name: "a.md", tokens: 2 }] },
    ],
  });
  expect(s.limit).toBeUndefined();
  expect(s.more).toHaveLength(1);
  expect(s.inside[0]?.tokens).toBe(5);
});

test("the room GitHub Copilot keeps free is not in the session", () => {
  const parts = [
    { name: "System prompt", tokens: 7300 },
    { name: "Messages", tokens: 5700 },
    { name: "Free space", tokens: 163_400 },
    { name: "Buffer", tokens: 10_000 },
  ];
  const s = sorted({ at: 1, text: "", groups: [{ title: "", parts }] });
  expect(s.inside.map((r) => r.name)).toEqual(["System prompt", "Messages"]);
  expect([s.buffer, s.limit]).toEqual([10_000, 176_400]);
});
