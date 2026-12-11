import { afterEach, describe, expect, it } from "vitest";
import { linkFailureWords } from "./links";
import { dismissNotice, failureWords, getNotice, notice, noticeFailure } from "./notice";
import { HostError } from "./transport";

describe("the window's notice", () => {
  afterEach(() => dismissNotice());

  it("stays until it is closed or replaced", () => {
    notice("The host is not connected.");
    const first = getNotice();
    expect(first?.text).toBe("The host is not connected.");
    // The same sentence again is the same notice (no flicker, no new announcement).
    notice("The host is not connected. ");
    expect(getNotice()).toBe(first);
    notice("Another thing went wrong.");
    expect(getNotice()?.text).toBe("Another thing went wrong.");
    // Closing an older notice does not close the one that replaced it.
    dismissNotice(first?.id);
    expect(getNotice()?.text).toBe("Another thing went wrong.");
    dismissNotice();
    expect(getNotice()).toBeNull();
    notice("   ");
    expect(getNotice()).toBeNull();
  });

  it("says the host's own sentence, after a lead when given", () => {
    expect(failureWords("The host is not connected")).toBe("The host is not connected.");
    expect(failureWords("The host is not connected.", "Not saved")).toBe("Not saved. The host is not connected.");
    expect(failureWords("", "Not saved.")).toBe("Not saved. Something went wrong.");
    noticeFailure("The text size was not saved")(new HostError("unavailable", "The host is not connected."));
    expect(getNotice()?.text).toBe("The text size was not saved. The host is not connected.");
  });

  it("tells where a link's address went", () => {
    expect(linkFailureWords("https://example.com/a", true)).toBe("That link could not be opened. Its address was copied: paste it into your browser.");
    expect(linkFailureWords("https://example.com/a", false)).toBe("That link could not be opened. Its address is https://example.com/a");
  });
});
