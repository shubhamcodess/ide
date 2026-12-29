import { expect, test } from "vitest";
import { orgFrom } from "../core/agentOrgs";

test("a session belongs to the nearest folder that is known", () => {
  const acme = { root: "/w/acme", name: "Acme" };
  const all = { root: "/w", name: "All" };
  const pay = { root: "/w/acme/pay", name: "Pay" };
  expect(orgFrom("/w/acme/pay", [all, acme], [pay])).toEqual(acme);
  expect(orgFrom("/w/acme/pay", [], [all, acme])).toEqual(acme);
  expect(orgFrom("/w/acme-old/x", [acme], [])).toEqual({ root: "/w/acme-old/x", name: "x" });
});
