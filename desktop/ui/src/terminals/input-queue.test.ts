import { describe, expect, it } from "vitest";
import { InputQueue } from "./input-queue";

const enc = new TextEncoder();
const dec = new TextDecoder();

/** A sender whose requests finish only when the test says so. */
function manualSender() {
  const sent: string[] = [];
  const waiting: (() => void)[] = [];
  const failing: ((e: Error) => void)[] = [];
  const send = (bytes: Uint8Array) =>
    new Promise<void>((ok, bad) => {
      sent.push(dec.decode(bytes));
      waiting.push(ok);
      failing.push(bad);
    });
  const settle = async () => {
    waiting.shift()?.();
    failing.shift();
    await new Promise((r) => setTimeout(r, 0));
  };
  const fail = async () => {
    waiting.shift();
    failing.shift()?.(new Error("gone"));
    await new Promise((r) => setTimeout(r, 0));
  };
  return { sent, send, settle, fail, inFlight: () => waiting.length };
}

describe("InputQueue", () => {
  it("keeps one request in flight and joins what was typed meanwhile, in order", async () => {
    const s = manualSender();
    const q = new InputQueue(s.send);
    q.push(enc.encode("e"));
    q.push(enc.encode("c"));
    q.push(enc.encode("h"));
    q.push(enc.encode("o"));
    expect(s.sent).toEqual(["e"]);
    expect(s.inFlight()).toBe(1);
    await s.settle();
    expect(s.sent).toEqual(["e", "cho"]);
    q.push(enc.encode(" ok\r"));
    await s.settle();
    expect(s.sent).toEqual(["e", "cho", " ok\r"]);
    await s.settle();
    expect(s.inFlight()).toBe(0);
    expect(s.sent.join("")).toBe("echo ok\r");
  });

  it("splits large pastes into requests under the limit, without reordering", async () => {
    const s = manualSender();
    const q = new InputQueue(s.send, 4);
    q.push(enc.encode("ab"));
    q.push(enc.encode("cdefghij"));
    q.push(enc.encode("k"));
    for (let i = 0; i < 5; i++) await s.settle();
    expect(s.sent).toEqual(["ab", "cdef", "ghij", "k"]);
  });

  it("drops what waited when a request fails, then carries on", async () => {
    const s = manualSender();
    const errors: unknown[] = [];
    const q = new InputQueue(s.send, 1024, (e) => errors.push(e));
    q.push(enc.encode("a"));
    q.push(enc.encode("b"));
    await s.fail();
    expect(errors).toHaveLength(1);
    expect(q.pending).toBe(0);
    q.push(enc.encode("c"));
    await s.settle();
    expect(s.sent).toEqual(["a", "c"]);
  });

  it("sends nothing once closed", async () => {
    const s = manualSender();
    const q = new InputQueue(s.send);
    q.push(enc.encode("x"));
    q.push(enc.encode("y"));
    q.close();
    await s.settle();
    q.push(enc.encode("z"));
    await s.settle();
    expect(s.sent).toEqual(["x"]);
  });
});
