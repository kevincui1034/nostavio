import { describe, expect, it } from "vitest";
import { AI_ASK_YES, automationQuestion, pressLine, signInAsk, siteOf, stepLine } from "./asks";

describe("the automation consent", () => {
  it("uses the agent for the matching use while keeping the wire option intact", () => {
    const need = { prompt: "Let Claude draft this written answer from your own material?", options: [AI_ASK_YES, "No"] };
    const row = { agent: "codex", problem: null, byAgent: [], runs: 0, tokens: 0 } as const;
    expect(automationQuestion(need, [
      { ...row, kind: "unknownFields", agent: "claude", byAgent: [] },
      { ...row, kind: "writtenAnswers", byAgent: [] },
    ])).toEqual({ prompt: "Let Codex draft this written answer from your own material?", yes: "Yes, let Codex" });
    expect(need.options[0]).toBe("Yes, let Claude");
    expect(automationQuestion(need, [])?.yes).toBe("Yes, let the agent");
    expect(automationQuestion({ ...need, options: ["Yes", "No"] }, [])).toBeNull();
  });
});

describe("the sign-in card", () => {
  it("names the one thing the site asks for", () => {
    expect(signInAsk("Sign in")).toBe("Sign in");
    expect(signInAsk("The site wants you to sign in.")).toBe("Sign in");
    expect(signInAsk("Create your account")).toBe("Create your account");
    expect(signInAsk("Register to continue")).toBe("Create your account");
    expect(signInAsk("Enter the code we sent")).toBe("Enter the code");
    expect(signInAsk("Two-factor verification")).toBe("Enter the code");
    expect(signInAsk("Type your password, press Continue")).toBe("Type your password, press Continue");
  });

  it("reads the host's own prompts (live walkthrough: a sign-in gate read as account creation)", () => {
    expect(signInAsk("Sign in to pinecrest, or create your account there.")).toBe("Sign in");
    expect(signInAsk("Create your account on saltmarsh.")).toBe("Create your account");
    expect(signInAsk("Enter the code kestrelpay sent you.")).toBe("Enter the code");
    expect(signInAsk("Sign in again to glasswing: the session expired.")).toBe("Sign in");
  });

  it("names the company site in mono", () => {
    expect(siteOf({ tenant: "tallowind.wd5" }, "tallowind.wd5.myworkdayjobs.example")).toBe("TALLOWIND.WD5");
    expect(siteOf(null, "careers.fernway.example")).toBe("CAREERS.FERNWAY.EXAMPLE");
    expect(siteOf(null, "")).toBe("THE COMPANY SITE");
    // Before the first step the prompt names the site (the loopback replica's host is 127.0.0.1).
    expect(siteOf(null, "127.0.0.1", "Sign in to pinecrest, or create your account there.")).toBe("PINECREST");
    expect(siteOf(null, "127.0.0.1", "Create your account on tallowind.wd5.")).toBe("TALLOWIND.WD5");
    expect(siteOf(null, "127.0.0.1", "Enter the code kestrelpay sent you.")).toBe("KESTRELPAY");
    expect(siteOf(null, "careers.fernway.example", "Sign in")).toBe("CAREERS.FERNWAY.EXAMPLE");
    expect(siteOf({ tenant: "glasswing" }, "127.0.0.1", "Sign in to other.")).toBe("GLASSWING");
  });
});

describe("the step card", () => {
  it("says which step, and its heading", () => {
    expect(stepLine({ step: 3, of: 7, label: "My Experience" })).toBe("STEP 3 OF 7 · MY EXPERIENCE");
    expect(stepLine({ step: 2, of: null, label: "" })).toBe("STEP 2");
    expect(stepLine(null)).toBeNull();
  });

  it("names the first step too, and the title alone when the site gives no count", () => {
    expect(stepLine({ step: 1, of: 7, label: "My Information" })).toBe("STEP 1 OF 7 · MY INFORMATION");
    expect(stepLine({ step: 2, of: null, label: "Questions" })).toBe("QUESTIONS");
    expect(stepLine({ step: 4, of: 7, label: "  " })).toBe("STEP 4 OF 7");
  });

  it("says what to press, in the site's own words", () => {
    expect(pressLine({ press: "Save and Continue" })).toBe('Press "Save and Continue" on the site');
    expect(pressLine({ press: "  Next \n step " })).toBe('Press "Next step" on the site');
    expect(pressLine({ press: "" })).toBeNull();
    expect(pressLine(null)).toBeNull();
  });
});
