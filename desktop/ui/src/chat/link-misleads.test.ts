// Security round (H9h): a link whose words read as a site's address but which goes to another
// site asks first; one whose words match where it goes, or are plain words, opens as before.

import { describe, expect, it } from "vitest";
import { inlineText, linkMisleads, parseInline, realDestination } from "./markdown";

describe("words that name the site the link goes to", () => {
  it("open at once: case, a www., a trailing slash or dot, the scheme's own port make no difference", () => {
    expect(linkMisleads("https://bank.example", "https://bank.example/")).toBe(false);
    expect(linkMisleads("https://bank.example/", "https://bank.example")).toBe(false);
    expect(linkMisleads("BANK.Example", "https://bank.example/login")).toBe(false);
    expect(linkMisleads("https://BANK.EXAMPLE/Login", "https://bank.example/login")).toBe(false);
    expect(linkMisleads("www.bank.example", "https://bank.example")).toBe(false);
    expect(linkMisleads("bank.example", "https://www.bank.example/start")).toBe(false);
    expect(linkMisleads("bank.example/login", "https://bank.example/other")).toBe(false);
    expect(linkMisleads("bank.example.", "https://bank.example")).toBe(false);
    expect(linkMisleads("bank.example:443", "https://bank.example")).toBe(false);
    expect(linkMisleads("http://bank.example", "https://bank.example")).toBe(false);
    expect(linkMisleads("bank.example:8443/x", "https://bank.example:8443/y")).toBe(false);
  });

  it("an autolink (the address is its own words) never asks", () => {
    const [link] = parseInline("https://bank.example/login");
    expect(link.t).toBe("link");
    if (link.t === "link") expect(linkMisleads(inlineText(link.c), link.href)).toBe(false);
  });
});

describe("words that name another site", () => {
  it("ask first: another host, written with or without a scheme or a path", () => {
    expect(linkMisleads("https://bank.example", "https://evil.example/")).toBe(true);
    expect(linkMisleads("bank.example/login", "https://bank-login.example/verify")).toBe(true);
    expect(linkMisleads("www.bank.example", "https://bank.example.evil.example")).toBe(true);
    expect(linkMisleads("bank.example", "https://sub.bank.example")).toBe(true);
    // A user name in the destination is not its host.
    expect(linkMisleads("https://bank.example", "https://bank.example@evil.example/")).toBe(true);
  });

  it("ask first: another port", () => {
    expect(linkMisleads("bank.example:8443", "https://bank.example")).toBe(true);
    expect(linkMisleads("bank.example", "https://bank.example:8443/")).toBe(true);
    expect(linkMisleads("https://bank.example:444", "https://bank.example:443")).toBe(true);
  });

  it("ask first: a look-alike (an IDN or punycode host differs from its plain twin)", () => {
    const cyrillic = "bаnk.example"; // а is Cyrillic
    const puny = new URL(`https://${cyrillic}`).href;
    expect(puny).toMatch(/xn--/);
    expect(linkMisleads(cyrillic, "https://bank.example")).toBe(true);
    expect(linkMisleads("bank.example", puny)).toBe(true);
    expect(linkMisleads("https://bank.example", `https://${cyrillic}/login`)).toBe(true);
    // The same look-alike on both sides is where the words say it goes.
    expect(linkMisleads(cyrillic, puny)).toBe(false);
  });

  it("ask first: words with a hidden character that read as the site", () => {
    expect(linkMisleads("bank\u200B.example", "https://evil.example")).toBe(true);
    expect(linkMisleads("https://bank.ex\u00ADample", "https://evil.example")).toBe(true);
  });
});

describe("plain words", () => {
  it("open at once, whatever the destination", () => {
    for (const words of ["the docs", "Tidewatch", "here", "README.md", "Node.js", "src/app.ts", "e.g.", "v1.2.3", "3.14", "the bank.example page", ""]) {
      expect(linkMisleads(words, "https://evil.example/x"), words).toBe(false);
    }
  });
});

describe("the real destination", () => {
  it("is the parsed address: a look-alike host in its xn-- form", () => {
    expect(realDestination("https://bаnk.example/login")).toMatch(/^https:\/\/xn--[a-z0-9-]+\.example\/login$/);
    expect(realDestination("https://bank-login.example/verify")).toBe("https://bank-login.example/verify");
  });
});
