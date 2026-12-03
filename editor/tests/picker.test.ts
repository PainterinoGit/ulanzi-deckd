import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { resetSession } from "../src/lib/api.svelte";
import { resetIcons } from "../src/lib/icons.svelte";
import { service, status } from "./fake";
import { action, profileFile, sample } from "./sample";

const $ = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
const all = (sel: string) => [...document.querySelectorAll(sel)];
async function settle(ms = 0) {
  for (let i = 0; i < 8; i++) {
    await vi.advanceTimersByTimeAsync(i ? 0 : ms);
    await tick();
  }
}
const set = (id: string, name: string, licence: string, over = {}) => ({ id, name, licence, installed: false, running: false, done: 0, total: 0, error: null, ...over });
const sets = (lucide = {}) => [set("lucide", "Lucide", "ISC", lucide), set("tabler", "Tabler", "MIT"), set("simple", "Simple Icons", "CC0")];

function setup(extra: Record<string, unknown> = {}) {
  const doc = sample();
  doc.pages.main.keys["2_0"] = structuredClone(doc.pages.main.keys["1_0"]);
  const p = profileFile(doc);
  const s = service({
    "GET /api/status": status(), "GET /api/editor/catalog": [action("com.ulanzi.ulanzideck.system.open", { Path: "" }, 1)],
    "GET /api/editor/packs": [{ id: "Pack", name: "Nice", icons: [{ id: "star.png", name: "star" }] }],
    "GET /api/editor/online": sets(),
    "POST /api/editor/online-index": (c: any) => ({ icons: c.body.set === "lucide" ? ["star", "airplay"] : ["other"] }),
    "POST /api/editor/online-data": (c: any) => Object.fromEntries(c.body.ids.map((i: string) => [i, `data:image/svg+xml;base64,${c.body.fg.slice(1)}`])),
    "POST /api/editor/online-icon": { icon: "icons/0123456789abcdef.svg" },
    "POST /api/editor/online-download": { started: true },
    "POST /api/editor/online-cancel": {},
    "POST /api/editor/online-delete": {},
    ...p.routes, ...extra,
  });
  return { p, s };
}
async function open() {
  location.hash = "#keys";
  render(App);
  await settle();
  await fireEvent.click($(`[data-slot="1_0"]`));
  await settle();
  await fireEvent.click($(`[data-icon-state="0"] .choose`));
  await settle();
}
async function choose(value: string) {
  await fireEvent.change($("#pack"), { target: { value } });
  await settle();
}
async function search(value: string) {
  await fireEvent.input($("#icon-search"), { target: { value } });
  await settle();
}
async function click(sel: string) {
  await fireEvent.click($(sel));
  await settle();
}

beforeEach(() => {
  vi.useFakeTimers();
  resetSession();
  resetIcons();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("online icons", () => {
  it("asks nothing online until asked", async () => {
    const { s } = setup();
    await open();
    await search("st");
    expect(s.calls.filter((c) => /online-/.test(c.path))).toHaveLength(0);
    expect($("#pack").textContent).toContain("Lucide (ISC)");
  });

  it("searches all sources without sending the search text", async () => {
    const { s } = setup();
    await open();
    await choose("all");
    await search("star");
    expect(all("[data-pack-icon]")).toHaveLength(1);
    expect(all("[data-online-icon]").map((e) => e.getAttribute("data-online-icon"))).toEqual(["lucide/star"]);
    expect(s.posts("/api/editor/online-index").map((c) => Object.keys(c.body))).toEqual([["set"], ["set"], ["set"]]);
  });

  it("sends set, id and colours when picked", async () => {
    const { s, p } = setup();
    await open();
    await choose("online:lucide");
    await fireEvent.change($("#icon-fg"), { target: { value: "#ff0000" } });
    await click("#icon-bg-on");
    await click(`[data-online-icon="lucide/airplay"]`);
    expect(s.posts("/api/editor/online-icon")[0].body).toEqual({ set: "lucide", id: "airplay", fg: "#ff0000", bg: "#000000" });
    await click("#save");
    expect(p.file.doc.pages.main.keys["1_0"].icons[0]).toBe("icons/0123456789abcdef.svg");
  });

  it("loads previews again in new colours", async () => {
    setup();
    await open();
    await choose("online:lucide");
    expect($(`[data-online-icon="lucide/star"] img`).getAttribute("src")).toContain("ffffff");
    await fireEvent.change($("#icon-fg"), { target: { value: "#00ff00" } });
    await settle();
    expect($(`[data-online-icon="lucide/star"] img`).getAttribute("src")).toContain("00ff00");
  });

  it("keeps local results when offline", async () => {
    setup({ "POST /api/editor/online-index": [502, { error: "keine Verbindung" }] });
    await open();
    await choose("all");
    await search("star");
    expect(all("[data-pack-icon]")).toHaveLength(1);
    expect(all(".offline")).toHaveLength(1);
    expect($(".offline").textContent).toContain("Nicht erreichbar: keine Verbindung");
  });

  it("stops loading previews after a batch without any", async () => {
    const ids = Array.from({ length: 40 }, (_, i) => `i${i}`);
    const { s } = setup({ "POST /api/editor/online-index": { icons: ids }, "POST /api/editor/online-data": {} });
    await open();
    await choose("online:lucide");
    expect(s.posts("/api/editor/online-data")).toHaveLength(1);
    expect(s.posts("/api/editor/online-data")[0].body.ids).toHaveLength(8);
    expect(all("[data-online-icon]")).toHaveLength(40);
  });

  it("does not ask for failed previews again until the source is chosen again", async () => {
    const { s } = setup({ "POST /api/editor/online-data": {} });
    await open();
    await choose("online:lucide");
    for (const text of ["s", "st", "sta"]) await search(text);
    await fireEvent.change($("#icon-fg"), { target: { value: "#00ff00" } });
    await settle();
    expect(s.posts("/api/editor/online-data")).toHaveLength(1);
    expect($(".offline").textContent).toContain("Vorschau");
    await choose("all");
    await choose("online:lucide");
    expect(s.posts("/api/editor/online-data").length).toBeGreaterThan(1);
  });

  it("puts a late pick on the key it was picked for", async () => {
    let answer!: (v: unknown) => void;
    const { p } = setup({ "POST /api/editor/online-icon": () => new Promise((r) => (answer = r)) });
    await open();
    await choose("online:lucide");
    await click(`[data-online-icon="lucide/star"]`);
    await click(`[data-slot="2_0"]`);
    answer({ icon: "icons/aaaaaaaaaaaaaaaa.svg" });
    await settle();
    await click("#save");
    expect(p.file.doc.pages.main.keys["1_0"].icons[0]).toBe("icons/aaaaaaaaaaaaaaaa.svg");
    expect(p.file.doc.pages.main.keys["2_0"].icons?.[0]).not.toBe("icons/aaaaaaaaaaaaaaaa.svg");
  });

  it("shows a download's progress and cancels it", async () => {
    const { s } = setup();
    await open();
    await click("#tab-download");
    expect($(`[data-set="simple"]`).textContent).toContain("CC0");
    s.routes["GET /api/editor/online"] = sets({ running: true, done: 5, total: 20 });
    await click(`[data-set="lucide"] .get`);
    expect(s.posts("/api/editor/online-download")[0].body).toEqual({ set: "lucide" });
    expect($<HTMLProgressElement>(`[data-set="lucide"] progress`).value).toBe(5);
    expect($(`[data-set="lucide"]`).textContent).toContain("5 / 20");
    s.routes["GET /api/editor/online"] = sets({ running: true, done: 15, total: 20 });
    await settle(1100);
    expect($<HTMLProgressElement>(`[data-set="lucide"] progress`).value).toBe(15);
    await click(`[data-set="lucide"] .stop`);
    expect(s.posts("/api/editor/online-cancel")).toHaveLength(1);
    s.routes["GET /api/editor/online"] = sets({ installed: true });
    await settle(1100);
    expect($(`[data-set="lucide"] progress`)).toBeNull();
    const before = s.calls.length;
    await settle(5000);
    expect(s.calls.slice(before).filter((c) => c.path === "/api/editor/online")).toHaveLength(0);
  });

  it("asks before deleting, in both tabs", async () => {
    const { s } = setup({ "GET /api/editor/online": sets({ installed: true }) });
    await open();
    await choose("online:lucide");
    await click("#pack-delete");
    expect(s.posts("/api/editor/online-delete")).toHaveLength(0);
    s.routes["GET /api/editor/online"] = sets();
    await click("#pack-delete-yes");
    expect(s.posts("/api/editor/online-delete")[0].body).toEqual({ set: "lucide" });
    expect($("#pack-delete")).toBeNull();
    await click("#tab-download");
    expect($(`[data-set="lucide"] .get`)).not.toBeNull();
  });
});
