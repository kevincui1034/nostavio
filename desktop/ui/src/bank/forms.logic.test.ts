import { describe, expect, it } from "vitest";
import type { ApplicationProfile } from "../host/gen";
import {
  addOrdered,
  currencyCode,
  dayWords,
  dismissOld,
  fromOld,
  legacyOf,
  legacyRatings,
  moveItem,
  parseOldPay,
  parseOldRatings,
  parseOldStart,
  parseWeeks,
  payPreview,
  removeAt,
  setCountry,
  startDay,
  startLine,
} from "./forms.logic";

describe("ordered lists", () => {
  const list = ["Computer Science", "Computer Engineering", "Engineering"];

  it("moves an item earlier and later", () => {
    expect(moveItem(list, 2, 0)).toEqual(["Engineering", "Computer Science", "Computer Engineering"]);
    expect(moveItem(list, 0, 1)).toEqual(["Computer Engineering", "Computer Science", "Engineering"]);
  });

  it("clamps and ignores moves that go nowhere", () => {
    expect(moveItem(list, 0, -1)).toEqual(list);
    expect(moveItem(list, 2, 9)).toEqual(list);
    expect(moveItem(list, 5, 0)).toEqual(list);
    expect(moveItem(list, 1, 1)).not.toBe(list);
  });

  it("adds without blanks or case-blind repeats, and removes by place", () => {
    expect(addOrdered(list, "  data   science ")).toEqual([...list, "data science"]);
    expect(addOrdered(list, "engineering")).toEqual(list);
    expect(addOrdered(list, "   ")).toEqual(list);
    expect(removeAt(list, 1)).toEqual(["Computer Science", "Engineering"]);
  });

  it("sets a country's yes or no once", () => {
    const one = setCountry([], "United States", "yes");
    expect(one).toEqual([{ country: "United States", answer: "yes" }]);
    expect(setCountry(one, "united states", "no")).toEqual([{ country: "United States", answer: "no" }]);
    expect(setCountry(one, "united states", "notApplicable")).toEqual([{ country: "United States", answer: "notApplicable" }]);
    expect(setCountry(one, " ", "no")).toEqual(one);
  });
});

describe("pay", () => {
  it("previews what a single-number field gets: the figure, never a guess", () => {
    expect(payPreview({ figure: 175000, low: 160000, high: 195000, currency: "USD" })).toBe("A SINGLE FIELD GETS 175,000 USD");
    expect(payPreview({ figure: null, low: 160000, high: 195000, currency: "USD" })).toBe("A SINGLE FIELD ASKS YOU");
    expect(payPreview(null)).toBe("A SINGLE FIELD ASKS YOU");
    expect(payPreview({ figure: 90000, low: null, high: null, currency: "" })).toBe("A SINGLE FIELD GETS 90,000");
  });

  it("reads a currency code", () => {
    expect(currencyCode(" eur ")).toBe("EUR");
    expect(currencyCode("")).toBe("");
    expect(currencyCode("euro")).toBeNull();
  });
});

describe("start", () => {
  const today = "2026-11-21";
  it("gives the date for today under each rule", () => {
    expect(startDay({ kind: "immediately" }, today)).toBe("2026-11-21");
    expect(startDay({ kind: "weeksAfterOffer", value: 2 }, today)).toBe("2026-12-05");
    expect(startDay({ kind: "date", value: "2027-01-11" }, today)).toBe("2027-01-11");
    expect(startDay(null, today)).toBeNull();
  });

  it("never gives a day that has passed", () => {
    expect(startDay({ kind: "date", value: "2026-10-01" }, today)).toBe(today);
  });

  it("writes the line under the rule", () => {
    expect(startLine({ kind: "weeksAfterOffer", value: 2 }, today)).toBe("TODAY THAT IS 5 DEC 2026");
    expect(startLine(null, today)).toBe("A DATE FIELD ASKS YOU");
    expect(dayWords("2027-01-11")).toBe("11 JAN 2027");
  });

  it("reads weeks", () => {
    expect(parseWeeks("2")).toBe(2);
    expect(parseWeeks("0")).toBe(0);
    expect(parseWeeks("53")).toBeNull();
    expect(parseWeeks("two")).toBeNull();
  });
});

describe("FROM BEFORE", () => {
  const p = {
    salary: "$170,000",
    salaryRule: null,
    startDate: "Two weeks",
    startRule: null,
    hearAbout: "Company careers page",
    hearAboutOrder: [],
  } satisfies Pick<ApplicationProfile, "salary" | "salaryRule" | "startDate" | "startRule" | "hearAbout" | "hearAboutOrder">;

  it("shows the old one-line answers until a rule replaces them", () => {
    expect(legacyOf(p)).toEqual({ pay: "$170,000", start: "Two weeks", heard: "Company careers page" });
    expect(legacyOf({ ...p, salaryRule: { figure: 1, low: null, high: null, currency: "USD" }, startRule: { kind: "immediately" }, hearAboutOrder: ["Job board"] })).toEqual({
      pay: null,
      start: null,
      heard: null,
    });
    expect(legacyOf({ ...p, salary: "  " }).pay).toBeNull();
  });

  it("shows old self ratings until a ratings rule replaces them", () => {
    expect(legacyRatings({ selfRatings: " Advanced ", ratingRule: null })).toBe("Advanced");
    expect(legacyRatings({ selfRatings: "Advanced", ratingRule: { default: "working", overrides: [], keepPrefilled: false } })).toBeNull();
    expect(legacyRatings({ selfRatings: "", ratingRule: null })).toBeNull();
  });
});

describe("Use it: pay", () => {
  it("reads one amount as the figure", () => {
    expect(parseOldPay("$170,000 a year")).toEqual({ figure: 170000, low: null, high: null, currency: "" });
    expect(parseOldPay("170k USD")).toEqual({ figure: 170000, low: null, high: null, currency: "USD" });
    expect(parseOldPay("€85.000")).toEqual({ figure: 85000, low: null, high: null, currency: "EUR" });
    expect(parseOldPay("85 000 EUR")).toEqual({ figure: 85000, low: null, high: null, currency: "EUR" });
    expect(parseOldPay("€85,000")).toEqual({ figure: 85000, low: null, high: null, currency: "EUR" });
    expect(parseOldPay("£1.2m")).toEqual({ figure: 1200000, low: null, high: null, currency: "GBP" });
  });

  it("reads two amounts as the range, the unit counting for both", () => {
    expect(parseOldPay("160-190k")).toEqual({ figure: null, low: 160000, high: 190000, currency: "" });
    expect(parseOldPay("$195,000 to $160,000 CAD")).toEqual({ figure: null, low: 160000, high: 195000, currency: "CAD" });
  });

  it("leaves what does not read", () => {
    expect(parseOldPay("Negotiable")).toBeNull();
    expect(parseOldPay("1, 2 or 3")).toBeNull();
    expect(parseOldPay("0")).toBeNull();
  });
});

describe("Use it: start", () => {
  it("reads the known phrases", () => {
    expect(parseOldStart("Immediately")).toEqual({ kind: "immediately" });
    expect(parseOldStart("ASAP")).toEqual({ kind: "immediately" });
    expect(parseOldStart("Two weeks after an offer")).toEqual({ kind: "weeksAfterOffer", value: 2 });
    expect(parseOldStart("2 weeks' notice")).toEqual({ kind: "weeksAfterOffer", value: 2 });
    expect(parseOldStart("a week")).toEqual({ kind: "weeksAfterOffer", value: 1 });
  });

  it("reads a written date", () => {
    expect(parseOldStart("2027-01-11")).toEqual({ kind: "date", value: "2027-01-11" });
    expect(parseOldStart("From 11 Jan 2027")).toEqual({ kind: "date", value: "2027-01-11" });
    expect(parseOldStart("January 11th, 2027")).toEqual({ kind: "date", value: "2027-01-11" });
    expect(parseOldStart("2027-02-30")).toBeNull();
  });

  it("never turns months into weeks, and leaves the rest", () => {
    expect(parseOldStart("One month after an offer")).toBeNull();
    expect(parseOldStart("When my visa clears")).toBeNull();
    expect(parseOldStart("")).toBeNull();
  });
});

describe("Use it: ratings, how you heard, the result", () => {
  it("reads a rung alone, or subjects with rungs", () => {
    expect(parseOldRatings("Advanced")).toEqual({ default: "advanced", overrides: [], keepPrefilled: false });
    expect(parseOldRatings("Rust: expert, Go: working")).toEqual({
      default: null,
      overrides: [
        { subject: "Rust", rung: "expert" },
        { subject: "Go", rung: "working" },
      ],
      keepPrefilled: false,
    });
    expect(parseOldRatings("Pretty good at most things")).toBeNull();
  });

  it("fills the rule where it parses, else hands the text back to finish", () => {
    expect(fromOld("pay", "$170,000")).toEqual({ kind: "rule", patch: { salaryRule: { figure: 170000, low: null, high: null, currency: "" } } });
    expect(fromOld("pay", "Depends on the role")).toEqual({ kind: "finish", text: "Depends on the role" });
    expect(fromOld("start", " Two weeks ")).toEqual({ kind: "rule", patch: { startRule: { kind: "weeksAfterOffer", value: 2 } } });
    expect(fromOld("start", "One month")).toEqual({ kind: "finish", text: "One month" });
    expect(fromOld("heard", "  A friend   at the company ")).toEqual({ kind: "rule", patch: { hearAboutOrder: ["A friend at the company"] } });
    expect(fromOld("ratings", "Mostly fine")).toEqual({ kind: "finish", text: "Mostly fine" });
  });

  it("dismiss empties the old field", () => {
    expect(dismissOld("pay")).toEqual({ salary: "" });
    expect(dismissOld("start")).toEqual({ startDate: "" });
    expect(dismissOld("heard")).toEqual({ hearAbout: "" });
    expect(dismissOld("ratings")).toEqual({ selfRatings: "" });
  });
});
