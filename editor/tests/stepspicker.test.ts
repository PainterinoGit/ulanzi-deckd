import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import StepsPicker from "../src/keys/StepsPicker.svelte";

afterEach(cleanup);

describe("steps editor", () => {
  it("adds, moves and removes steps and keeps the wait", async () => {
    const onchange = vi.fn();
    const two = [{ action: "", wait: 500 }, { action: "", wait: 0 }];
    render(StepsPicker, { value: two, onchange });
    await fireEvent.click(document.getElementById("add-step")!);
    expect(onchange).toHaveBeenLastCalledWith([...two, { action: "", param: {}, wait: 0 }]);
    await fireEvent.click(document.querySelectorAll<HTMLButtonElement>("button.icon")[1]);
    expect(onchange).toHaveBeenLastCalledWith([two[1], two[0]]);
    await fireEvent.click(document.querySelectorAll<HTMLButtonElement>("button.icon")[2]);
    expect(onchange).toHaveBeenLastCalledWith([two[1]]);
    const wait = document.querySelector<HTMLInputElement>("input[type=number]")!;
    await fireEvent.change(wait, { target: { value: "1200" } });
    expect(onchange).toHaveBeenLastCalledWith([{ action: "", wait: 1200 }, two[1]]);
  });
});
