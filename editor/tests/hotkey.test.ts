import { describe, expect, it } from "vitest";
import { hotkeyText } from "../src/lib/hotkey";

const press = (code: string, mods: Partial<Record<"metaKey" | "ctrlKey" | "shiftKey" | "altKey", boolean>> = {}) =>
  hotkeyText({ code, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, ...mods } as KeyboardEvent);

describe("hotkeyText", () => {
  it("writes combinations the way deckd reads them", () => {
    expect(press("KeyS", { metaKey: true, shiftKey: true })).toBe("Win+Shift+S");
    expect(press("F5", { ctrlKey: true })).toBe("Ctrl+F5");
    expect(press("Digit1", { altKey: true })).toBe("Alt+1");
    expect(press("Period", { metaKey: true })).toBe("Win+.");
    expect(press("Escape")).toBe("Esc");
    expect(press("Space", { ctrlKey: true, altKey: true })).toBe("Ctrl+Alt+Space");
  });
  it("knows only keys deckd can send", () => {
    expect(press("ArrowUp")).toBeNull();
    expect(press("ShiftLeft", { shiftKey: true })).toBeNull();
    expect(press("F25")).toBeNull();
  });
});
