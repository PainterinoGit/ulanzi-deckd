import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { readFileSync } from "node:fs";
import { resetSession } from "../src/lib/api.svelte";
import { service, status } from "./fake";
import { action, profileFile } from "./sample";

const $ = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
async function settle(ms = 0) {
  await vi.advanceTimersByTimeAsync(ms);
  await tick();
}
async function save() {
  await fireEvent.click($("#save"));
  await settle();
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
  it("gives a page its programs, not the start page", async () => {
    const p = profileFile();
    await open({ ...routes(p), "GET /api/editor/list/apps": { items: [{ value: "Photoshop.exe", label: "Photoshop.exe" }] } });
    expect($("#app-add")).toBeNull();
    await fireEvent.click($('[data-page="sub"]'));
    await settle();
    // Not a <select>: there an arrow key alone would already add a program.
    expect($("#app-add").tagName).toBe("DETAILS");
    await fireEvent.click($('button[data-offer="Photoshop.exe"]'));
    await settle();
    expect($('button[data-app="Photoshop.exe"]')).not.toBeNull();
    expect($<HTMLDetailsElement>("#app-add").open).toBe(false);
    expect($('button[data-offer="Photoshop.exe"]')).toBeNull();
    await save();
    expect(p.file.doc.pages.sub.apps).toEqual(["Photoshop.exe"]);
    await fireEvent.click($('button[data-app="Photoshop.exe"]'));
    await settle();
    expect($('button[data-app="Photoshop.exe"]')).toBeNull();
  });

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
    expect(p.file.doc.pages.main.keys["2_2"], "nothing is written before saving").toBeUndefined();
    await save();
    expect(p.file.doc.pages.main.keys["2_2"].title).toBe("Pad");
    await fireEvent.keyDown(key("2_2"), { key: "Delete" });
    await fireEvent.keyDown(key("2_2"), { key: "s", ctrlKey: true });
    await settle();
    expect(p.file.doc.pages.main.keys["2_2"]).toBeUndefined();
    await fireEvent.keyDown(key("2_2"), { key: "z", ctrlKey: true });
    await save();
    expect(p.file.doc.pages.main.keys["2_2"].title).toBe("Pad");
  });

  it("opens a folder by double click and goes to its page", async () => {
    await open(routes());
    await fireEvent.dblClick(key("0_0"));
    await settle();
    expect(key("0_0").textContent).toContain("Back");
  });

  it("opens the clock's page by double click on the display, with or without a folder key for it", async () => {
    const p = profileFile();
    p.file.doc.pages.dash = { name: "Dashboard", keys: { "1_0": { action: "x.y", title: "CPU", param: {}, font: {}, icons: [] } } };
    await open(routes(p));
    await fireEvent.dblClick($("[data-screen]"));
    await settle();
    expect(key("1_0").getAttribute("aria-label")).toBe("CPU");
  });

  it("takes the clock's folder from the profile", async () => {
    const p = profileFile();
    p.file.doc.clock_folder = "Sub";
    await open(routes(p));
    await fireEvent.dblClick($("[data-screen]"));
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
    await save();
    expect(p.file.doc.pages.sub).toBeUndefined();
    expect(key("1_0").textContent).toContain("Pad");
  });

  it("names the action groups in one language", async () => {
    await open(routes());
    await fireEvent.click(key("2_2"));
    await settle();
    const names = [...document.querySelectorAll(".actions h3")].map((e) => e.textContent);
    expect(names).toContain("System");
    expect(names.join()).not.toContain("/");
  });

  it("asks inside the window before it closes with unsaved changes", async () => {
    const p = profileFile();
    const sent: string[] = [];
    vi.stubGlobal("ipc", { postMessage: (m: string) => sent.push(m) });
    await open(routes(p));
    expect((window as any).__deckdClose()).toBe("close");
    await fireEvent.click(key("1_0"));
    await fireEvent.keyDown(key("1_0"), { key: "Delete" });
    expect((window as any).__deckdClose()).toBe("ask");
    await settle();
    await fireEvent.click($("#close-cancel"));
    await settle();
    expect([sent, $("#close-ask")]).toEqual([[], null]);
    (window as any).__deckdClose();
    await settle();
    await fireEvent.click($("#close-save"));
    await settle();
    expect(sent).toEqual(["close"]);
    expect(p.file.doc.pages.main.keys["1_0"]).toBeUndefined();
  });

  it("shows keys deckd draws itself as the deck shows them", async () => {
    const p = profileFile();
    p.file.doc.pages.main.keys["1_0"].action = "test.drawn";
    p.file.doc.pages.main.keys["1_0"].icons = ["icons/stale.svg"];
    const drawn = { ...action("test.drawn", {}, 1), drawn: { icon: "data:image/svg+xml;base64,AAAA", title: "AN" } };
    await open({ ...routes(p), "GET /api/editor/catalog": [drawn] });
    expect(key("1_0").querySelector("img")!.getAttribute("src")).toBe("data:image/svg+xml;base64,AAAA");
    expect(key("1_0").textContent).toContain("AN");
    await fireEvent.click(key("1_0"));
    await settle();
    expect($(".settings").textContent).toContain("zeichnet deckd selbst");
    expect($("[data-icon-state]")).toBeNull();
  });

  it("offers the take-over while there is only the Ulanzi profile", async () => {
    const s = await open({ ...routes(), "GET /api/editor/profile": { source: "ulanzi" }, "POST /api/profile/import": { pages: 1, keys: 1, icons: 0, missing: [] } });
    expect(document.querySelectorAll("[data-slot]")).toHaveLength(0);
    await fireEvent.click($("#take-over"));
    await settle();
    expect(s.posts("/api/profile/import")[0].body).toEqual({});
  });
});

describe("plugin settings page", () => {
  const url = "http://abc.localhost:1/x.ulanziPlugin/ui.html";
  const withPlugin = () => {
    const p = profileFile();
    p.file.doc.pages.main.keys["2_0"] = { action: "dev.x.one", title: "P", param: {}, font: {}, icons: [] };
    return p;
  };
  const frame = () => $<HTMLIFrameElement>("iframe");

  it("is shown for a plugin's key, kept alive, and closed", async () => {
    const s = await open({ ...routes(withPlugin()), "POST /api/editor/plugin/open": { url }, "POST /api/editor/plugin/close": {} });
    await fireEvent.click(key("2_0"));
    await settle();
    expect(frame().getAttribute("src")).toBe(url);
    expect(frame().getAttribute("sandbox")).toBe("allow-scripts allow-same-origin allow-forms");
    expect(s.posts("/api/editor/plugin/open").map((c) => c.body)).toEqual([{ page: "main", slot: "2_0" }]);
    await settle(10000);
    expect(s.posts("/api/editor/plugin/open")).toHaveLength(2);
    await fireEvent.click(key("1_0"));
    await settle();
    expect([frame(), s.posts("/api/editor/plugin/close").length]).toEqual([null, 1]);
  });

  it("says why there is none, and waits for unsaved changes", async () => {
    const s = await open({ ...routes(withPlugin()), "POST /api/editor/plugin/open": { url: null, why: "off" }, "POST /api/editor/plugin/close": {} });
    await fireEvent.click(key("2_0"));
    await settle();
    expect([frame(), document.body.textContent?.includes("ausgeschaltet")]).toEqual([null, true]);
    await fireEvent.click(key("1_0"));
    await fireEvent.change($("#s-title"), { target: { value: "n" } });
    const asked = s.posts("/api/editor/plugin/open").length;
    await fireEvent.click(key("2_0"));
    await settle();
    expect(s.posts("/api/editor/plugin/open")).toHaveLength(asked);
    expect(document.body.textContent).toContain("Erst speichern");
  });
});

describe("page canvas", () => {
  async function canvas(p = profileFile()) {
    await open(routes(p));
    return p;
  }
  const name = (page: string) => $<HTMLButtonElement>(`[data-card="${page}"] .card-name`);

  it("shows every page as a card with its links, next to the page list", async () => {
    await canvas();
    expect($('[data-card="main"]')).not.toBeNull();
    expect($('[data-card="sub"]')).not.toBeNull();
    expect($('[data-page="sub"]')).not.toBeNull();
    expect(document.querySelectorAll('path[data-link="main:0_0"]')).toHaveLength(1);
    expect($("#view-canvas")).toBeNull(); // one view, no switch
    expect($('.inspector [data-slot="0_0"]')).not.toBeNull();
  });

  it("opens with every card in view", async () => {
    const size = (name: "clientWidth" | "clientHeight") => vi.spyOn(HTMLElement.prototype, name, "get").mockReturnValue(300);
    const spies = [size("clientWidth"), size("clientHeight")];
    await canvas();
    expect($(".world").getAttribute("style")).not.toContain("scale(1)"); // two cards side by side need less than that
    spies.forEach((spy) => spy.mockRestore());
  });

  it("keeps what is placed absolutely inside its scrolling column", async () => {
    // Without this a hidden label far down the inspector gives the whole window a second scrollbar.
    expect(readFileSync("src/app.css", "utf8")).toMatch(/[.]editor > [*] [{][^}]*position: relative/);
  });

  it("moves a card with the arrow keys and saves the place", async () => {
    const p = await canvas();
    await fireEvent.keyDown(name("sub"), { key: "ArrowRight" });
    await save();
    expect(p.file.doc.pages.sub.at).toEqual([242, 0]);
  });

  it("moves a card by dragging its name, and a click alone changes nothing", async () => {
    const p = await canvas();
    await fireEvent.pointerDown(name("sub"), { button: 0, buttons: 1, clientX: 100, clientY: 100 });
    await fireEvent.pointerUp(window, { clientX: 101, clientY: 100 });
    expect($<HTMLButtonElement>("#save").disabled).toBe(true);
    await fireEvent.pointerDown(name("sub"), { button: 0, buttons: 1, clientX: 100, clientY: 100 });
    await fireEvent.pointerMove(window, { buttons: 1, clientX: 140, clientY: 130 });
    await fireEvent.pointerUp(window, { clientX: 140, clientY: 130 });
    await save();
    expect(p.file.doc.pages.sub.at).toEqual([272, 30]);
  });

  it("edits the page of a clicked card on the right", async () => {
    await canvas();
    await fireEvent.click($('[data-card="sub"]'));
    await settle();
    expect($<HTMLInputElement>(".inspector #page-name").value).toBe("Sub");
    expect($('.inspector [data-slot="0_0"]').getAttribute("aria-label")).toBe("Back");
    expect($(".inspector #page-delete")).not.toBeNull();
  });

  it("selects a key pressed on a card, without linking or changing anything", async () => {
    await canvas();
    const k = $('[data-card="sub"] [data-key="1_0"]');
    await fireEvent.pointerDown(k, { button: 0, buttons: 1, clientX: 10, clientY: 10 });
    await fireEvent.pointerMove(k, { buttons: 1, clientX: 11, clientY: 10 }); // a shaky hand
    await fireEvent.pointerUp(k);
    await settle();
    expect(key("1_0").getAttribute("aria-pressed")).toBe("true");
    expect($<HTMLInputElement>("#page-name").value).toBe("Sub");
    expect(k.classList.contains("picked")).toBe(true);
    expect($("#canvas-note").textContent).toBe("");
    expect($<HTMLButtonElement>("#save").disabled).toBe(true);
  });

  it("deletes only the picked link, not the selected key as well", async () => {
    await canvas();
    await fireEvent.click(key("1_0"));
    await fireEvent.pointerDown($(".lines .hit"), { button: 0, buttons: 1 });
    await fireEvent.keyDown(window, { key: "Delete" });
    await settle();
    expect(line("main:0_0")).toBeNull();
    expect(key("1_0").classList.contains("empty")).toBe(false);
    // A press outside the canvas drops the picked line.
    await fireEvent.click($("#undo"));
    await fireEvent.pointerDown($(".lines .hit"), { button: 0, buttons: 1 });
    await fireEvent.pointerDown(key("1_0"));
    await fireEvent.click(key("1_0"));
    await fireEvent.keyDown(window, { key: "Delete" });
    await settle();
    expect(line("main:0_0")).not.toBeNull();
    expect(key("1_0").classList.contains("empty")).toBe(true);
  });

  const mini = (page: string, slot: string) => $(`[data-card="${page}"] [data-key="${slot}"]`);
  const line = (id: string) => $(`path[data-link="${id}"]`);
  async function dragKey(from: Element, onto: Element) {
    await fireEvent.pointerDown(from, { button: 0, buttons: 1 });
    await fireEvent.pointerMove(onto, { buttons: 1, clientX: 50, clientY: 50 });
    await fireEvent.pointerUp(onto);
    await settle();
  }

  it("links a key dragged onto a card, one undo step with the Back key", async () => {
    const p = profileFile();
    p.file.doc.pages.sub.keys = {};
    await canvas(p);
    await dragKey(mini("main", "2_2"), $('[data-card="sub"]'));
    expect(line("main:2_2")).not.toBeNull();
    expect(mini("sub", "0_0").getAttribute("aria-label")).not.toBe(mini("sub", "1_0").getAttribute("aria-label"));
    await fireEvent.click($("#undo"));
    await settle();
    expect(line("main:2_2")).toBeNull();
    expect($<HTMLButtonElement>("#save").disabled).toBe(true);
  });

  it("leaves every card where it was when linking and unlinking", async () => {
    const p = profileFile();
    p.file.doc.pages.lone = { name: "Lone", keys: {} };
    await canvas(p);
    const spot = () => $('[data-card="lone"]').getAttribute("style");
    const before = spot();
    await dragKey(mini("main", "2_2"), $('[data-card="lone"]'));
    expect(line("main:2_2")).not.toBeNull();
    expect(spot()).toBe(before);
    await fireEvent.pointerDown($('.hit[data-hit="main:2_2"]'), { button: 0, buttons: 1 });
    await fireEvent.click($("#unlink"));
    await settle();
    expect(line("main:2_2")).toBeNull();
    expect(spot()).toBe(before);
  });

  it("never scrolls or pans the surface for a pressed card", async () => {
    await canvas();
    const surface = $(".surface");
    Object.defineProperties(surface, { clientWidth: { value: 100 }, clientHeight: { value: 100 } }); // card sticks out
    const view = () => $(".world").getAttribute("style");
    const name = $('[data-card="sub"] .card-name');
    const focus = vi.spyOn(name, "focus");
    const before = view();
    await fireEvent.pointerDown(name, { button: 0, buttons: 1 });
    expect(focus).toHaveBeenCalledWith({ preventScroll: true });
    expect(view()).toBe(before);
    await fireEvent.pointerUp(window);
    name.blur();
    name.focus(); // keyboard
    await settle();
    expect(view()).not.toBe(before);
    expect(readFileSync("src/app.css", "utf8")).toMatch(/\.surface \{[^}]*overflow: clip/); // `hidden` can still be scrolled by focus
  });

  it("takes one undo for a held arrow key", async () => {
    await canvas();
    const name = $('[data-card="sub"] .card-name');
    const spot = () => $('[data-card="sub"]').getAttribute("style");
    const before = spot();
    await fireEvent.keyDown(name, { key: "ArrowRight" });
    for (let i = 0; i < 3; i++) await fireEvent.keyDown(name, { key: "ArrowRight", repeat: true });
    await fireEvent.click($("#undo"));
    await settle();
    expect(spot()).toBe(before);
    expect($<HTMLButtonElement>("#save").disabled).toBe(true);
  });

  it("counts a card put back where it was as no change", async () => {
    await canvas();
    await fireEvent.pointerDown($('[data-card="sub"] .card-name'), { button: 0, buttons: 1, clientX: 100, clientY: 100 });
    await fireEvent.pointerMove(window, { buttons: 1, clientX: 140, clientY: 100 });
    await fireEvent.pointerMove(window, { buttons: 1, clientX: 100, clientY: 100 });
    await fireEvent.pointerUp(window);
    await settle();
    expect($<HTMLButtonElement>("#save").disabled).toBe(true);
  });

  it("starts a line at its dot and keeps it visible when zoomed out", async () => {
    await canvas();
    const dot = $(".lines.dots circle");
    expect(line("main:0_0").getAttribute("d")).toMatch(new RegExp(`^M${dot.getAttribute("cx")} ${dot.getAttribute("cy")}C`));
    expect(readFileSync("src/app.css", "utf8")).toMatch(/[.]lines [.]line [{][^}]*vector-effect: non-scaling-stroke/);
  });

  it("draws the lines over the cards but leaves the keys under them clickable", async () => {
    await canvas();
    expect(line("main:0_0").closest("svg")!.classList.contains("dots")).toBe(true); // the layer after the cards
    expect($(".hit").closest("svg")!.classList.contains("dots")).toBe(false);
  });

  it("says that a used key stays as it is", async () => {
    await canvas();
    await dragKey(mini("main", "1_0"), $('[data-card="sub"]'));
    expect(line("main:1_0")).toBeNull();
    expect($("#canvas-note").textContent).not.toBe("");
    expect($<HTMLButtonElement>("#save").disabled).toBe(true);
  });

  it("leaves no drag line behind when released on the surface", async () => {
    await canvas();
    await fireEvent.pointerDown(mini("main", "2_2"), { button: 0, buttons: 1 });
    await fireEvent.pointerMove($(".surface"), { buttons: 1, clientX: 50, clientY: 50 });
    expect($(".lines.dots .dragging")).not.toBeNull(); // above the cards
    await fireEvent.pointerUp($(".surface"));
    await settle();
    expect($(".lines .dragging")).toBeNull();
    expect($<HTMLButtonElement>("#save").disabled).toBe(true);
  });

  it("removes a link with Delete or its button", async () => {
    await canvas();
    for (const remove of [() => fireEvent.keyDown(window, { key: "Delete" }), () => fireEvent.click($("#unlink"))]) {
      await fireEvent.pointerDown($(".lines .hit"), { button: 0, buttons: 1 });
      await remove();
      await settle();
      expect(line("main:0_0")).toBeNull();
      expect($("#unlink")).toBeNull();
      await fireEvent.click($("#undo"));
      await settle();
      expect(line("main:0_0")).not.toBeNull();
    }
  });
});
