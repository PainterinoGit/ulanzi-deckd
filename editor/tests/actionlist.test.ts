import { cleanup, render } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import ActionList from "../src/keys/ActionList.svelte";
import { action } from "./sample";

afterEach(cleanup);

describe("action list", () => {
  it("lists the variants of a family once", () => {
    const voice = (id: string) => ({ ...action(`com.deckd.voice.${id}`, {}, 2), group: "voice", family: "Stimme" });
    render(ActionList, { catalog: [voice("demon"), voice("robot"), action("com.deckd.typetext", { Text: "" }, 1)], onadd: vi.fn() });
    const items = [...document.querySelectorAll("button.item")];
    expect(items.map((b) => b.getAttribute("data-action"))).toEqual(["com.deckd.voice.demon", "com.deckd.typetext"]);
    expect(items[0].textContent).toBe("Stimme");
  });
});
