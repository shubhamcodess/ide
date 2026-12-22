import { describe, expect, it } from "vitest";
import { brief, placeNote } from "../editor/issueNote";

describe("the note beside a problem", () => {
  it("says long messages in fewer words", () => {
    expect(
      brief(
        "The method getValid(String, String, Integer, String) of type com.acme.impl.OrderImpl must override or implement a supertype method",
      ),
    ).toBe("Overrides nothing");
    expect(
      brief(
        "The type OrderImpl must implement the inherited abstract method com.acme.Orders.getValid(String, String, Integer)",
      ),
    ).toBe("Must implement Orders.getValid(…)");
    expect(brief("The import java.util.Date is never used")).toBe(
      "The import java.util.Date is never used",
    );
  });
  it("keeps the types where they are the point", () => {
    const text =
      "The method pay(int, java.lang.String) in the type Orders is not applicable for the arguments (int, int)";
    expect(brief(text)).toBe("Orders.pay(int, String) does not take (int, int)");
  });
  it("stays on one row where it fits", () => {
    expect(placeNote([100, 900, 900], 1000, 300, 20, 460)).toEqual({
      left: 120,
      width: 460,
      rows: 1,
    });
  });
  it("wraps only over rows that are free", () => {
    expect(placeNote([600, 300, 300, 300], 1000, 700, 20, 460)).toEqual({
      left: 620,
      width: 380,
      rows: 3,
    });
    // The next row reaches further: starting past it clears both.
    expect(placeNote([600, 650, 300, 300], 1000, 700, 20, 460)).toEqual({
      left: 670,
      width: 330,
      rows: 3,
    });
  });
  it("gives the most room when nothing fits, and none when there is none", () => {
    const most = { left: 620, width: 380, rows: 1 };
    expect(placeNote([600, 990, 990], 1000, 500, 20, 460)).toEqual(most);
    // A few words of a long sentence say nothing.
    expect(placeNote([600, 990, 990], 1000, 5000, 20, 460)).toBeNull();
    expect(placeNote([880, 990], 1000, 90, 20, 460)).toEqual({ left: 900, width: 100, rows: 1 });
    expect(placeNote([950, 100], 1000, 300, 20, 460)).toBeNull();
  });
});
