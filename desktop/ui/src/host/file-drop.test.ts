import { PhysicalPosition } from "@tauri-apps/api/dpi";
import { describe, expect, it } from "vitest";
import { fileDropOf } from "./file-drop";

const at = new PhysicalPosition(10, 20);
const RESUME = "C:\\demo\\resume.pdf";

describe("a system file drop on the window", () => {
  it("carries the dropped paths", () => {
    expect(fileDropOf({ type: "drop", paths: [RESUME], position: at })).toEqual({ kind: "drop", paths: [RESUME] });
    expect(fileDropOf({ type: "enter", paths: [RESUME], position: at })).toEqual({ kind: "enter", paths: [RESUME] });
  });

  it("over and leave carry none", () => {
    expect(fileDropOf({ type: "over", position: at })).toEqual({ kind: "over", paths: [] });
    expect(fileDropOf({ type: "leave" })).toEqual({ kind: "leave", paths: [] });
  });
});
