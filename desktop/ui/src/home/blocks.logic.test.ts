import { describe, expect, it } from "vitest";
import { localDay } from "../deck/sheets/track.logic";
import { detectedAgents } from "../host/mock-chat";
import { blockerOf, blocksOf, dayWords, firstNameOf, stateLine, type BlocksInput } from "./blocks.logic";
import { FLIGHT_SHOWN, flightWord, inFlightOf } from "./flight.logic";
import { stripOf, STRIP_DAYS } from "./strip.logic";
import { DAY, NOW, deckApps, fixture, status } from "./test-fixtures";

describe("the state line", () => {
  it("counts what needs the user, else what runs, else nothing", () => {
    expect(stateLine(3, 2, null)).toBe("3 things need you.");
    expect(stateLine(1, 0, null)).toBe("1 thing needs you.");
    expect(stateLine(0, 2, null)).toBe("2 applications are running.");
    expect(stateLine(0, 1, null)).toBe("1 application is running.");
    expect(stateLine(0, 0, null)).toBe("Nothing needs you.");
  });

  it("may lead with the bank's first name", () => {
    expect(stateLine(3, 0, "Avery")).toBe("Avery, 3 things need you.");
    expect(stateLine(0, 0, "Avery")).toBe("Avery, nothing needs you.");
    expect(firstNameOf("Avery Quinn")).toBe("Avery");
    expect(firstNameOf("  ")).toBeNull();
    expect(firstNameOf(null)).toBeNull();
    expect(firstNameOf("42")).toBeNull();
  });

  it("the day in mono", () => {
    expect(dayWords(new Date(2026, 10, 20, 9).getTime())).toBe("FRIDAY 20 NOVEMBER");
  });
});

describe("what blocks a launch", () => {
  it("no agent first, then Chrome missing, then Chrome not set up", () => {
    const chrome = fixture.status.chrome;
    expect(blockerOf(status(), detectedAgents(["claude"]))).toBeNull();
    expect(blockerOf(status({ chrome: { ...chrome, profileReady: false } }), detectedAgents(["none"]))).toEqual({ kind: "agent" });
    expect(blockerOf(status({ chrome: { ...chrome, found: false, profileReady: false } }), detectedAgents(["claude"]))).toEqual({ kind: "chromeMissing" });
    expect(blockerOf(status({ chrome: { ...chrome, profileReady: false } }), detectedAgents(["claude"]))).toEqual({ kind: "chromeSetup" });
    // Agents unknown (the lookup failed): only Chrome can be said.
    expect(blockerOf(status(), null)).toBeNull();
  });
});

describe("which blocks show", () => {
  const quiet: BlocksInput = { loading: false, pickUp: false, needs: 0, running: 0, paused: false, away: 0, strip: false };

  it("a quiet day: the greeting and Start something only", () => {
    expect(blocksOf(quiet)).toEqual({ pickUp: false, needs: false, inFlight: false, away: false, start: true, strip: false });
  });

  it("a busy day: every block with something in it", () => {
    expect(blocksOf({ loading: false, pickUp: true, needs: 8, running: 2, paused: false, away: 4, strip: true })).toEqual({
      pickUp: true,
      needs: true,
      inFlight: true,
      away: true,
      start: true,
      strip: true,
    });
  });

  it("a paused queue shows In flight even with nothing running", () => {
    expect(blocksOf({ ...quiet, paused: true }).inFlight).toBe(true);
  });

  it("loading: nothing that could flash in or out, only Start something", () => {
    expect(blocksOf({ loading: true, pickUp: true, needs: 3, running: 1, paused: true, away: 2, strip: true })).toEqual({
      pickUp: false,
      needs: false,
      inFlight: false,
      away: false,
      start: true,
      strip: false,
    });
  });
});

describe("in flight", () => {
  it("the deck's IN FLIGHT applications, furthest along first, at most four", () => {
    const { shown, total } = inFlightOf(deckApps());
    expect(total).toBe(3);
    expect(shown.map((a) => a.id)).toEqual(["app-loomstack", "app-northcove", "app-halden"]);
    expect(FLIGHT_SHOWN).toBe(4);
  });

  it("says where each is", () => {
    const apps = deckApps();
    const word = (id: string) => {
      const a = apps.find((x) => x.id === id);
      return a ? flightWord(a) : "";
    };
    expect(word("app-loomstack")).toBe("SENDING");
    expect(word("app-northcove")).toBe("TAILORING THE RÉSUMÉ");
    expect(word("app-halden")).toBe("QUEUED 1");
  });
});

describe("the last 14 days", () => {
  it("a day per column, today last, ticks for sends and marks for follow-ups", () => {
    const days = stripOf(deckApps(), [{ followUp: localDay(NOW - 3 * DAY) }, { followUp: localDay(NOW + 4 * DAY) }], NOW);
    expect(days).toHaveLength(STRIP_DAYS);
    expect(days[STRIP_DAYS - 1].day).toBe(localDay(NOW));
    // Saltmarsh was sent on 19 Nov (this PC's day of that instant); Cindervale on 30 Oct is outside.
    expect(days.find((d) => d.day === localDay(Date.parse("2026-11-19T07:00:00Z")))?.sent).toBe(1);
    expect(days.reduce((n, d) => n + d.sent, 0)).toBe(1);
    expect(days.filter((d) => d.followUp).map((d) => d.day)).toEqual([localDay(NOW - 3 * DAY)]);
  });
});
