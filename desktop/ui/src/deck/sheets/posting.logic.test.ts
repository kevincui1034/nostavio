import { describe, expect, it } from "vitest";
import { captionOf, sectionsOf } from "./posting.logic";

describe("the posting's text", () => {
  it("cuts the description into headed sections with bullets", () => {
    const s = sectionsOf("Saltmarsh is hiring.\n\nWhat you'll need:\n- Kafka\n- PostgreSQL\n\nNice to have:\n* Airflow\n");
    expect(s).toEqual([
      { heading: "", paragraphs: ["Saltmarsh is hiring."], bullets: [] },
      { heading: "What you'll need", paragraphs: [], bullets: ["Kafka", "PostgreSQL"] },
      { heading: "Nice to have", paragraphs: [], bullets: ["Airflow"] },
    ]);
  });

  it("reads capitals as a heading and drops empty sections", () => {
    expect(sectionsOf("ABOUT US\nWe ship.\nBENEFITS:\n")).toEqual([{ heading: "ABOUT US", paragraphs: ["We ship."], bullets: [] }]);
    expect(sectionsOf("")).toEqual([]);
  });

  it("captions the copy", () => {
    const day = () => "21 Nov";
    expect(captionOf({ frozen: true, takenAt: "2026-11-21T09:00:00Z" }, day)).toBe("SAVED 21 NOV");
    expect(captionOf({ frozen: false, takenAt: "2026-11-21T09:00:00Z" }, day)).toBe("LIVE COPY");
  });
});
