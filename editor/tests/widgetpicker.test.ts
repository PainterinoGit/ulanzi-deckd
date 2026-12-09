import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import WidgetPicker from "../src/keys/WidgetPicker.svelte";

afterEach(cleanup);
const card = (name: string) => [...document.querySelectorAll<HTMLButtonElement>("button.tile")].find((b) => b.textContent?.includes(name))!;

describe("widget library", () => {
  it("adds a clicked card, removes it on the next click and keeps bare names", async () => {
    const onchange = vi.fn();
    const { rerender } = render(WidgetPicker, { value: [], onchange });
    await fireEvent.click(card("Ping"));
    expect(onchange).toHaveBeenLastCalledWith(["latency"]);
    await rerender({ value: ["latency"], onchange });
    expect(card("Ping").getAttribute("aria-pressed")).toBe("true");
    await fireEvent.click(card("Ping"));
    expect(onchange).toHaveBeenLastCalledWith([]);
  });

  it("filters by the search text", async () => {
    render(WidgetPicker, { value: [], onchange: vi.fn() });
    const all = document.querySelectorAll("button.tile").length;
    await fireEvent.input(document.querySelector("input[type=search]")!, { target: { value: "zzz" } });
    expect(document.querySelectorAll("button.tile").length).toBe(0);
    expect(all).toBe(14);
  });
});
