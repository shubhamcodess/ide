import { describe, expect, it } from "vitest";
import trial from "../../trial/orders.json";
import { alike, alone, due, numberOf, parse, resolve } from "../core/steerRules";
import { type At, Pretend } from "./steerPretend";

const at = (a?: At) => new Pretend(trial.files, a);

describe("the 60 orders of the trial", () => {
  for (const o of trial.orders as { id: string; read: string; want: string[]; at?: At }[])
    it(`${o.id} ${o.read}`, () => {
      expect(at(o.at).say(o.read)).toEqual({ done: o.want, lost: [] });
      // As a recogniser may write it: no marks, no capitals.
      expect(at(o.at).say(o.read.toLowerCase().replace(/[.,]/g, "")).done).toEqual(o.want);
    });
});

describe("words", () => {
  it("numbers are read as they are said", () => {
    for (const [t, n] of [
      ["30", 30],
      ["thirty", 30],
      ["one hundred and five", 105],
      ["one twenty five", 125],
      ["two hundred eighteen", 218],
      ["twelve hundred", 1200],
      ["three four two", 342],
      ["one thousand two hundred", 1200],
      ["1,204", 1204],
      ["to", 2],
      ["forty-two", 42],
      ["thirty nice", undefined],
      ["", undefined],
    ] as const)
      expect(numberOf(t), t).toBe(n);
  });

  it("the goal of the plan, in one breath without a mark", () => {
    const w = at();
    expect(
      w.say(
        "open the files panel scroll go to the microservices folder expand it open the order service go to line 30 open the agent panel click the mic",
      ),
    ).toEqual({
      done: [
        "panel files",
        "scroll down",
        "folder microservices",
        "expand microservices",
        "file microservices/order-service/src/main/java/shop/order/OrderService.java",
        "line 30",
        "agent",
        "talk",
      ],
      lost: [],
    });
  });

  it("a polite one is the same one, and one that was nearly heard too", () => {
    expect(at().say("Okay, now please open the files panel for me").done).toEqual(["panel files"]);
    expect(at().say("School down").done).toEqual(["scroll down"]);
    expect(at().say("Go to lion 30").done).toEqual(["line 30"]);
    expect(at().say("Expanded the micro services folder").done).toEqual(["expand microservices"]);
    expect(at().say("Open the invoise repositery").done[0]).toMatch(/InvoiceRepository\.kt$/);
    expect(at().say("Open varehouse controller").done[0]).toMatch(/WarehouseController\.java$/);
  });

  it("what changes or destroys something has no rule", () => {
    for (const t of [
      "Delete this file",
      "Run the tests",
      "Commit and push",
      "Push it",
      "Rename order service",
      "Stop the application",
      "Deploy to production",
      "Discard my changes",
    ])
      expect(at().say(t).done, t).toEqual([]);
  });

  it("one step that fits no rule, and nothing is done", () => {
    const r = at().say("Open the files panel and then make me a coffee");
    expect(r.done).toEqual([]);
    expect(r.lost.length).toBe(1);
  });

  it("send is said alone", () => {
    expect(parse("send").orders.map((o) => o.what)).toEqual(["send"]);
    expect(parse("open the agent panel and send").orders).toEqual([]);
    expect(parse("send it to the customer").orders).toEqual([]);
  });

  it("ordinary talk does nothing", () => {
    for (const t of [
      "So yesterday we talked about the order service and why it is slow.",
      "I think we should go back to what we said in the meeting.",
      "Can you open the window, it is hot in here.",
      "Let's stop here for lunch.",
      "He will send the invoice on Monday.",
      "The top line is that revenue goes up.",
      "We close at five.",
      "Yes, that is number two on my list.",
      "Go on, I am listening.",
    ]) {
      const { done } = at().say(t);
      expect(
        done.filter((d) => !d.startsWith("none")),
        t,
      ).toEqual([]);
    }
  });
});

describe("names", () => {
  it("what one sees comes first, and two that fit are a question", () => {
    expect(at().say("open application yaml").done).toEqual(["ask 2"]);
    const w = at({
      open: [
        "microservices",
        "microservices/billing",
        "microservices/billing/src",
        "microservices/billing/src/main",
        "microservices/billing/src/main/resources",
      ],
    });
    expect(w.say("open application dot yaml").done[0]).toMatch(/billing.*application\.yaml$/);
    const q = at();
    q.say("open application yaml");
    expect(q.say("two").done[0]).toMatch(/^pick .*application\.yaml$/);
    expect(at().say("two").done).toEqual([]);
  });

  it("a name that is not there is not guessed", () => {
    expect(at().say("open the payment gateway").done).toEqual(["none payment gateway"]);
    expect(alike("order service", "OrderServer")).toBeLessThan(0.93);
    expect(alike("cart", "Card")).toBeLessThan(0.8);
    expect(alike("cafca stock listener", "KafkaStockListener")).toBeGreaterThan(0.85);
  });

  it("this Java file is the one below the folder just opened", () => {
    const seen = {
      rows: [
        { path: "a", dir: true },
        { path: "a/X.java", dir: false },
        { path: "Y.java", dir: false },
      ],
      last: { path: "a", dir: true },
      files: [],
      folders: [],
      choices: 0,
    };
    const [o] = parse("open this Java file", seen).orders;
    expect(o && resolve(o, seen).map((s) => s.path)).toEqual(["a/X.java"]);
  });
});

describe("when", () => {
  it("what hangs in the air is waited for", () => {
    expect(due(parse("go to line"), 400, false)).toBe(false);
    expect(due(parse("go to line"), 1200, false)).toBe(true);
    expect(due(parse("go to line 30"), 400, false)).toBe(true);
    expect(due(parse("go to line 30"), 200, false)).toBe(false);
    expect(due(parse("go to line 30"), 0, true)).toBe(true);
  });

  it("in a message an order counts only alone after a pause", () => {
    expect(alone("Check the null handling.", "Check the null handling. Stop.")).toEqual({
      what: "stop",
      keep: "Check the null handling.",
    });
    expect(alone("", "Send.")).toEqual({ what: "send", keep: "" });
    expect(alone("Check", "Check the null handling and send")).toBeUndefined();
    expect(alone("Make it", "Make it stop when the queue is empty")).toBeUndefined();
    expect(alone("Fix this.", "Fix this. Send an event.")).toBeUndefined();
  });
});
