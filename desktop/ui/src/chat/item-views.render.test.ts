// Security round (H9g, H9h) as drawn: a permission card shows the real command first, the
// agent's description under it, every hidden character as a token with the card's note; a tool
// row marks them too; a link whose words name another site carries the confirm's trigger.

import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { ChatItem, ChatItemBody } from "../host/gen";
import { PermissionCard, ToolCard } from "./item-views";
import { Inlines } from "./markdown-view";
import { parseInline } from "./markdown";

type Perm = Extract<ChatItemBody, { kind: "permission" }>;

const card = (body: Partial<Perm>) => {
  const item: ChatItem & { body: Perm } = {
    id: "i1",
    chatId: "c1",
    seq: 1,
    turn: 1,
    at: "2026-11-20T09:00:00Z",
    body: { kind: "permission", requestId: "r1", tool: "Bash", summary: "Count the writes", detail: "go run ./cmd/stats", prefix: "go run", decision: null, ...body },
  };
  return renderToStaticMarkup(createElement(PermissionCard, { chatId: "c1", item, offline: false, agentWord: "CLAUDE CODE", cards: true }));
};

describe("the permission card", () => {
  it("shows the real command before the agent's own description", () => {
    const html = card({});
    const command = html.indexOf("go run ./cmd/stats");
    const said = html.indexOf("Count the writes");
    expect(command).toBeGreaterThan(-1);
    expect(said).toBeGreaterThan(command);
    expect(html).toContain("THE AGENT SAYS");
    expect(html).not.toContain("HIDDEN CHARACTERS");
  });

  it("draws hidden and bidirectional characters as tokens, with the card's note", () => {
    const html = card({ detail: "go run ./cmd/stats\u202E; rm -rf ./data\u202C", summary: "Count\u200D the writes" });
    expect(html).toContain("⟨U+202E⟩");
    expect(html).toContain("⟨U+202C⟩");
    expect(html).toContain("⟨U+200D⟩");
    expect(html).not.toMatch(/[\u202A-\u202E\u200B-\u200F]/);
    expect(html).toContain("HIDDEN CHARACTERS SHOWN AS ⟨U+…⟩");
  });

  it("with no command, the description is the card's line (once)", () => {
    const html = card({ detail: "", prefix: null, summary: "Fetch the station list" });
    expect(html.match(/Fetch the station list/g)).toHaveLength(1);
    expect(html).not.toContain("THE AGENT SAYS");
  });
});

describe("a tool row", () => {
  it("marks a hidden character in what it ran, and says so", () => {
    const body: Extract<ChatItemBody, { kind: "tool" }> = { kind: "tool", tool: "Bash", verb: "ran", status: "done", summary: "", input: "npm\u200Btest", output: "", ms: null };
    const html = renderToStaticMarkup(createElement(ToolCard, { body }));
    expect(html).toContain("npm<span");
    expect(html).toContain("⟨U+200B⟩");
    expect(html).toContain("HIDDEN CHARACTERS SHOWN AS ⟨U+…⟩");
    expect(html).not.toContain("\u200B");
  });
});

describe("a link in a reply", () => {
  it("whose words name another site waits for a confirm; plain words do not", () => {
    const misleading = renderToStaticMarkup(createElement(Inlines, { nodes: parseInline("[bank.example/login](https://bank-login.example/verify)") }));
    expect(misleading).toContain("data-confirm-trigger");
    const plain = renderToStaticMarkup(createElement(Inlines, { nodes: parseInline("[the docs](https://docs.tidewatch.example)") }));
    expect(plain).not.toContain("data-confirm-trigger");
    expect(plain).toContain('href="https://docs.tidewatch.example"');
  });
});
