import { describe, expect, it } from "vitest";
import { checkAddr, cleanCode, hostLabel, nextRow, pairFailure } from "./hosts-model";

describe("checkAddr", () => {
  it("accepts host:port, with or without ws://", () => {
    expect(checkAddr(" 100.64.0.7:7420 ")).toEqual({ ok: true, addr: "100.64.0.7:7420" });
    expect(checkAddr("ws://100.64.0.7:7420/")).toEqual({ ok: true, addr: "100.64.0.7:7420" });
    expect(checkAddr("studio:7420")).toEqual({ ok: true, addr: "studio:7420" });
  });

  it("says what is missing", () => {
    expect(checkAddr("")).toEqual({ ok: false, reason: "Type the address shown on that PC" });
    expect(checkAddr("100.64.0.7")).toMatchObject({ ok: false, reason: "Add the port, as in 100.64.0.7:7420" });
    expect(checkAddr("100.64.0.7:0")).toMatchObject({ ok: false });
    expect(checkAddr("100.64 .0.7:7420")).toMatchObject({ ok: false, reason: "The address has a space in it" });
  });
});

describe("pairFailure", () => {
  it("puts the host's words plainly", () => {
    expect(pairFailure({ code: "pair_rejected", message: "wrong code" })).toBe("Wrong code");
    expect(pairFailure({ code: "pair_rejected", message: "wrong code; the code was voided, show a new code on the host" })).toBe("Wrong code");
    expect(pairFailure({ code: "pair_rejected", message: "the code expired; show a new code on the host" })).toBe("Code expired");
    expect(pairFailure({ code: "pair_rejected", message: "no pairing code is active; show a new code on the host" })).toBe("Code expired");
    expect(pairFailure({ code: "pair_rejected", message: "the host declined the pairing" })).toBe("That PC declined");
    expect(pairFailure({ code: "pair_rejected", message: "the host did not confirm in time" })).toBe("That PC declined");
    expect(pairFailure({ code: "pair_rejected", message: "cannot reach the host at 100.64.0.9:7420: connection refused" })).toBe("Could not reach it");
    expect(pairFailure({ code: "timeout", message: "The host did not answer in time" })).toBe("Could not reach it");
  });

  it("passes the address check's own line through", () => {
    expect(pairFailure({ code: "bad_request", message: "Add the port, as in 100.64.0.7:7420" })).toBe("Add the port, as in 100.64.0.7:7420");
  });

  it("falls back", () => {
    expect(pairFailure({ code: "internal", message: "boom" })).toBe("Pairing failed");
  });
});

describe("keys and codes", () => {
  it("cycles through host rows", () => {
    expect(nextRow("ArrowDown", 2, 3)).toBe(0);
    expect(nextRow("ArrowUp", 0, 3)).toBe(2);
    expect(nextRow("Home", 2, 3)).toBe(0);
    expect(nextRow("x", 0, 3)).toBeNull();
  });

  it("drops spaces and dashes from a typed code", () => {
    expect(cleanCode(" 4821 3907 ")).toBe("48213907");
    expect(cleanCode("4821-3907")).toBe("48213907");
  });
});

describe("the host chip", () => {
  const base = { conn: { state: "connected", hostName: "pc", demo: false, sandbox: true } as const, host: { kind: "local" } as const, sandbox: true, demo: false, revokedBy: null };

  it("reads THIS PC · SANDBOX on a sandbox host", () => {
    expect(hostLabel(base)).toEqual({ name: "THIS PC", mode: "SANDBOX", live: true });
  });

  it("reads REVOKED (citron) on the chip itself when that PC revoked this device", () => {
    expect(hostLabel({ ...base, revokedBy: "Studio PC" })).toEqual({ name: "STUDIO PC", mode: "REVOKED", live: false, revoked: true });
    const remote = { kind: "remote", id: "d1", name: "Studio PC", addr: "100.64.0.7:7420" } as const;
    expect(hostLabel({ ...base, host: remote, conn: { state: "offline", error: "revoked", code: "revoked" } }).mode).toBe("REVOKED");
  });

  it("reads the connection state while down", () => {
    expect(hostLabel({ ...base, conn: { state: "reconnecting", attempt: 2, error: "x" } }).mode).toBe("RECONNECTING");
  });
});
