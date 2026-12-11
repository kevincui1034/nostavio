import { describe, expect, it } from "vitest";
import { MESSAGE_LINK_MS, MESSAGE_MS, messageMs } from "./marks";

describe("how long a field's message stays", () => {
  it("gives a plain word time to be read", () => {
    expect(messageMs({})).toBe(MESSAGE_MS);
    expect(messageMs({ details: [] })).toBe(MESSAGE_MS);
    expect(MESSAGE_MS).toBeGreaterThanOrEqual(4000);
  });

  it("keeps a link to what was added for longer", () => {
    expect(messageMs({ openId: "app-1" })).toBe(MESSAGE_LINK_MS);
  });

  it("keeps refused links until they are replaced or the field is edited", () => {
    expect(messageMs({ details: [{ link: "x", reason: "Not a job posting." }] })).toBeNull();
    expect(messageMs({ details: [{}], openId: "app-1" })).toBeNull();
  });
});
