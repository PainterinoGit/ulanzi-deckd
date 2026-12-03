import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { resetSession } from "../src/lib/api.svelte";
import { service, status } from "./fake";

// jsdom draws nothing: the resizing is stood in for.
const cover = vi.fn(async (_f: File, w: number, h: number, type: string) => `data:${type};base64,${w}x${h}`);
vi.mock("../src/setup/resize", () => ({ cover: (...a: [File, number, number, string]) => cover(...a) }));

const $ = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
async function settle(ms = 0) {
  await vi.advanceTimersByTimeAsync(ms);
  await tick();
}
async function open(profile: unknown) {
  const s = service({ "GET /api/status": status(), "GET /api/editor/profile": profile, "PUT /api/editor/profile": { rev: "2" },
    "POST /api/editor/screen-picture": (c: { body: { kind: string } }) => ({ icon: `icons/${c.body.kind}.x` }), "POST /api/editor/icon-data": {} });
  location.hash = "#setup";
  render(App);
  await settle();
  return s;
}
const own = (extra: object = {}) => ({ source: "own", rev: "1", doc: { version: 1, name: "n", start_page: "a", font: {}, pages: { a: { name: "Main", keys: {} } }, ...extra } });

beforeEach(() => {
  vi.useFakeTimers();
  resetSession();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("device settings", () => {
  it("shows the profile's values and saves changes", async () => {
    const s = await open(own({ brightness: 55 }));
    expect($<HTMLInputElement>("#brightness").value).toBe("55");
    expect($<HTMLSelectElement>("#clock-view").value).toBe("clock");
    expect($<HTMLSelectElement>("#standby").value).toBe("0");
    await fireEvent.change($("#brightness"), { target: { value: "30" } });
    await fireEvent.change($("#clock-view"), { target: { value: "stats" } });
    await fireEvent.change($("#standby"), { target: { value: "15" } });
    await fireEvent.click($("#save"));
    await settle();
    const doc = s.posts("/api/editor/profile")[0].body.doc;
    expect([doc.brightness, doc.clock, doc.standby_minutes]).toEqual([30, { view: "stats" }, 15]);
  });

  it("brings pictures to the deck's sizes and keeps them in the profile", async () => {
    const s = await open(own({ clock_background: "icons/old.png" }));
    const file = new File(["x"], "a.png", { type: "image/png" });
    await fireEvent.change($("#standby-file"), { target: { files: [file] } });
    await settle();
    await fireEvent.click($("#background-remove"));
    await fireEvent.click($("#save"));
    await settle();
    expect(s.posts("/api/editor/screen-picture")[0].body).toEqual({ kind: "standby", data: "data:image/jpeg;base64,1220x708" });
    const doc = s.posts("/api/editor/profile")[0].body.doc;
    expect([doc.standby_picture, doc.clock_background]).toEqual(["icons/standby.x", ""]);
    await fireEvent.change($("#background-file"), { target: { files: [file] } });
    await settle();
    expect(s.posts("/api/editor/screen-picture")[1].body.data).toBe("data:image/png;base64,458x196");
  });

  it("is not offered before deckd has its own profile", async () => {
    await open({ source: "ulanzi" });
    expect($("#s-device")).toBeNull();
  });
});
