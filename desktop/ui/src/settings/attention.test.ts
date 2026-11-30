// The rail's needs-attention dots, from the demo fixture's status.

import { describe, expect, it } from "vitest";
import demo from "../host/fixtures/demo.json";
import type { AgentInfo, BoardStatus, DemoFixture, PortalSession } from "../host/gen";
import { attentionPages, chosenAgent } from "./attention";

const f = demo as unknown as DemoFixture;
const agent = (kind: AgentInfo["kind"], signedIn: AgentInfo["signedIn"] = "yes"): AgentInfo => ({ ...(f.agents[0] as AgentInfo), kind, signedIn, canStart: true });
const board = (failures: number): BoardStatus => ({ ...f.boards[0], failures });
const session = (state: PortalSession["state"]): PortalSession => ({ ...f.sessions[0], state });
const base = { status: f.status, settings: f.settings, agents: [agent("claude"), agent("codex")], boards: [board(0)], sessions: [session("signedIn")] };

describe("needs-attention dots", () => {
  it("has none when everything is ready", () => {
    expect([...attentionPages(base)]).toEqual([]);
  });

  it("counts nothing that is still loading", () => {
    expect([...attentionPages({ status: null, settings: null, agents: null, boards: null, sessions: null })]).toEqual([]);
  });

  it("dots Agents when no agent is found", () => {
    expect(attentionPages({ ...base, agents: [] }).has("agents")).toBe(true);
  });

  it("dots Agents when the chosen agent is signed out, and not for another one", () => {
    const codexOut = [agent("claude"), agent("codex", "no")];
    const settings = { ...f.settings, automation: { ...f.settings.automation, defaultAgent: "codex" as const } };
    expect(chosenAgent(settings, codexOut)?.kind).toBe("codex");
    expect(attentionPages({ ...base, settings, agents: codexOut }).has("agents")).toBe(true);
    // Automation on Automatic: the agent new chats start on counts.
    const auto = { ...f.settings, automation: { ...f.settings.automation, defaultAgent: null }, chat: { ...f.settings.chat, defaultAgent: "claude" as const } };
    expect(attentionPages({ ...base, settings: auto, agents: codexOut }).has("agents")).toBe(false);
    expect(attentionPages({ ...base, settings: auto, agents: [agent("claude", "no"), agent("codex")] }).has("agents")).toBe(true);
    // Not known is not signed out.
    expect(attentionPages({ ...base, settings: auto, agents: [agent("claude", "unknown")] }).has("agents")).toBe(false);
  });

  it("dots Chrome when it is not found or its profile is not set up", () => {
    expect(attentionPages({ ...base, status: { ...f.status, chrome: { ...f.status.chrome, profileReady: false } } }).has("chrome")).toBe(true);
    expect(attentionPages({ ...base, status: { ...f.status, chrome: { ...f.status.chrome, found: false } } }).has("chrome")).toBe(true);
  });

  it("dots Job boards only when every board fails", () => {
    expect(attentionPages({ ...base, boards: [board(2), board(0)] }).has("boards")).toBe(false);
    expect(attentionPages({ ...base, boards: [board(2), board(1)] }).has("boards")).toBe(true);
    expect(attentionPages({ ...base, boards: [] }).has("boards")).toBe(false);
  });

  it("dots Company sites when a session asks for a sign-in", () => {
    expect(attentionPages({ ...base, sessions: [session("signedIn"), session("signedOut")] }).has("sites")).toBe(true);
    expect(attentionPages({ ...base, sessions: [session("stale")] }).has("sites")).toBe(true);
    expect(attentionPages({ ...base, sessions: [session("unknown")] }).has("sites")).toBe(false);
  });

  it("dots Web view only while it is failing", () => {
    const web = (state: "off" | "linking" | "on" | "failing") => ({ ...f.status, webView: { ...f.status.webView, state } });
    expect(attentionPages({ ...base, status: web("failing") }).has("web-view")).toBe(true);
    for (const s of ["off", "linking", "on"] as const) expect(attentionPages({ ...base, status: web(s) }).has("web-view")).toBe(false);
  });

  it("reads the demo as it ships: one company site signed out", () => {
    const sites = attentionPages({ ...base, sessions: f.sessions });
    expect(sites.has("sites")).toBe(f.sessions.some((s) => s.state === "signedOut" || s.state === "stale"));
  });
});
