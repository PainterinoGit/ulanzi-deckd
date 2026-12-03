import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { resetSession } from "../src/lib/api.svelte";
import { service, status } from "./fake";
import { action, profileFile } from "./sample";

const $ = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
async function settle(ms = 0) {
  await vi.advanceTimersByTimeAsync(ms);
  await tick();
}
const key = (slot: string) => $<HTMLButtonElement>(`[data-slot="${slot}"]`);

export function routes(p = profileFile()) {
  return {
    "GET /api/status": status(),
    "GET /api/editor/catalog": [action("com.ulanzi.ulanzideck.system.open", { Path: "" }, 1), action("com.ulanzi.ulanzideck.page.folder", {}, 1), action("com.ulanzi.ulanzideck.page.back", {}, 1), { ...action("x.pages", {}, 1), group: "pages" }],
    "GET /api/editor/packs": [],
    ...p.routes,
  };
}

async function open(r: Record<string, unknown>) {
  const s = service(r);
  location.hash = "#keys";
  render(App);
  await settle();
  return s;
}

beforeEach(() => {
  vi.useFakeTimers();
  resetSession();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("keys view", () => {
  it("shows the start page as a grid of 13 keys", async () => {
    await open(routes());
    expect(document.querySelectorAll("[data-slot]")).toHaveLength(13);
    expect(key("1_0").textContent).toContain("Pad");
  });

  it("copies, pastes, deletes and undoes with the keyboard", async () => {
    const p = profileFile();
    await open(routes(p));
    await fireEvent.click(key("1_0"));
    await fireEvent.keyDown(key("1_0"), { key: "c", ctrlKey: true });
    await fireEvent.click(key("2_2"));
    await fireEvent.keyDown(key("2_2"), { key: "v", ctrlKey: true });
    await settle();
    expect(p.file.doc.pages.main.keys["2_2"].title).toBe("Pad");
    await fireEvent.keyDown(key("2_2"), { key: "Delete" });
    await settle();
    expect(p.file.doc.pages.main.keys["2_2"]).toBeUndefined();
    await fireEvent.keyDown(key("2_2"), { key: "z", ctrlKey: true });
    await settle();
    expect(p.file.doc.pages.main.keys["2_2"].title).toBe("Pad");
  });

  it("opens a folder by double click and goes to its page", async () => {
    await open(routes());
    await fireEvent.dblClick(key("0_0"));
    await settle();
    expect(key("0_0").textContent).toContain("Back");
  });

  it("asks before deleting a page and never offers it for the start page", async () => {
    const p = profileFile();
    await open(routes(p));
    expect($("#page-delete")).toBeNull();
    await fireEvent.click($(`[data-page="sub"]`));
    await fireEvent.click($("#page-delete"));
    await settle();
    expect(p.file.doc.pages.sub).toBeDefined();
    await fireEvent.click($("#page-delete-yes"));
    await settle();
    expect(p.file.doc.pages.sub).toBeUndefined();
    expect(key("1_0").textContent).toContain("Pad");
  });

  it("names the action groups in one language", async () => {
    await open(routes());
    const names = [...document.querySelectorAll(".actions summary")].map((e) => e.textContent);
    expect(names).toContain("System");
    expect(names.join()).not.toContain("/");
  });

  it("offers the take-over while there is only the Ulanzi profile", async () => {
    const s = await open({ ...routes(), "GET /api/editor/profile": { source: "ulanzi" }, "POST /api/profile/import": { pages: 1, keys: 1, icons: 0, missing: [] } });
    expect(document.querySelectorAll("[data-slot]")).toHaveLength(0);
    await fireEvent.click($("#take-over"));
    await settle();
    expect(s.posts("/api/profile/import")[0].body).toEqual({ replace: false });
  });
});
