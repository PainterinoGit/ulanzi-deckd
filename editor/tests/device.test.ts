import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { resetSession } from "../src/lib/api.svelte";
import { service, status } from "./fake";

// jsdom draws nothing: the resizing is stood in for.
const cover = vi.fn(async (_f: File, w: number, h: number, type: string) => `data:${type};base64,${w}x${h}`);
vi.mock("../src/keys/resize", () => ({ cover: (...a: [File, number, number, string]) => cover(...a) }));

const $ = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
async function settle() {
  await vi.advanceTimersByTimeAsync(0);
  await tick();
}
async function click(sel: string) {
  await fireEvent.click($(sel));
  await settle();
}
async function open(extra: object = {}, view = "#keys") {
  const doc = { version: 1, name: "n", start_page: "a", font: {}, pages: { a: { name: "Main", keys: {} } }, ...extra };
  const s = service({
    "GET /api/status": status(), "GET /api/editor/catalog": [], "GET /api/editor/profile": { source: "own", rev: "1", doc },
    "PUT /api/editor/profile": { rev: "2" }, "POST /api/editor/icon-data": {},
    "POST /api/editor/screen-picture": (c: { body: { kind: string } }) => ({ icon: `icons/${c.body.kind}.x` }),
  });
  location.hash = view;
  render(App);
  await settle();
  return s;
}
const saved = (s: Awaited<ReturnType<typeof open>>) => s.posts("/api/editor/profile")[0].body.doc;
const file = () => new File(["x"], "a.png", { type: "image/png" });

beforeEach(() => {
  vi.useFakeTimers();
  resetSession();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("device settings in the app settings", () => {
  it("has brightness and standby in the settings", async () => {
    const s = await open({ brightness: 55 });
    expect($("#brightness")).toBeNull();
    await click("#app-settings");
    expect($<HTMLInputElement>("#brightness").value).toBe("55");
    expect($<HTMLSelectElement>("#standby").value).toBe("0");
    expect($("#clock-view")).toBeNull();
    await fireEvent.change($("#brightness"), { target: { value: "30" } });
    await fireEvent.change($("#standby"), { target: { value: "15" } });
    await fireEvent.change($("#standby-file"), { target: { files: [file()] } });
    await settle();
    await click("#save");
    expect(s.posts("/api/editor/screen-picture")[0].body).toEqual({ kind: "standby", data: "data:image/jpeg;base64,1220x708" });
    expect([saved(s).brightness, saved(s).standby_minutes, saved(s).standby_picture]).toEqual([30, 15, "icons/standby.x"]);
  });

  it("opens the clock settings from the clock display", async () => {
    const s = await open({ clock_background: "icons/old.png" });
    await click("[data-screen]");
    expect($("[data-screen]").getAttribute("aria-pressed")).toBe("true");
    await fireEvent.change($("#clock-view"), { target: { value: "stats" } });
    await click("#background-remove");
    await click("#save");
    expect([saved(s).clock, saved(s).clock_background]).toEqual([{ view: "stats" }, ""]);
    await fireEvent.change($("#background-file"), { target: { files: [file()] } });
    await settle();
    expect(s.posts("/api/editor/screen-picture")[0].body.data).toBe("data:image/png;base64,458x196");
    await click(`[data-slot="0_0"]`);
    expect($("#clock-view")).toBeNull();
  });

  it("offers pages no folder key opens as the clock's folder", async () => {
    await open({ pages: { a: { name: "Main", keys: {} }, b: { name: "Alone", keys: {} } } });
    await click("[data-screen]");
    expect([...$<HTMLSelectElement>("#clock-folder").options].map((o) => o.value)).toEqual(["Alone", "Dashboard"]);
  });

  it("chooses the folder the clock display opens", async () => {
    const folder = (title: string) => ({ action: "com.ulanzi.ulanzideck.page.folder", title, param: {}, font: {}, icons: [] });
    const s = await open({ pages: { a: { name: "Main", keys: { "0_0": folder("Dashboard"), "1_0": folder("System") } } } });
    await click("[data-screen]");
    expect($<HTMLSelectElement>("#clock-folder").value).toBe("Dashboard");
    await fireEvent.change($("#clock-folder"), { target: { value: "System" } });
    await click("#save");
    expect(saved(s).clock_folder).toBe("System");
  });

  it("keeps the setup free of them", async () => {
    await open({}, "#setup");
    expect($("#s-device")).toBeNull();
    expect($("#s-clock")).toBeNull();
    expect($("#brightness")).toBeNull();
  });
});
