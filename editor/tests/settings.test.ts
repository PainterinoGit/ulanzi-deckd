import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { resetSession } from "../src/lib/api.svelte";
import { resetIcons } from "../src/lib/icons.svelte";
import { service, status } from "./fake";
import { action, profileFile, sample } from "./sample";

const $ = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
async function settle() {
  await vi.advanceTimersByTimeAsync(0);
  await tick();
}
const label = (text: string) => text;
const field = (key: string, type: string, extra = {}) => ({ key, label: label(key), type, ...extra });

const catalog = [
  action("test.all", { Path: "" }, 2, [
    field("note", "text"), field("Url", "url"), field("Path", "program"), field("Sound", "sound"), field("Hotkey", "hotkey"),
    field("mode", "choice", { options: [{ value: "a", label: label("A") }, { value: "b", label: label("B") }] }),
    field("source", "list", { list: "obs.inputs", also: { sourcename: "label" } }),
    field("step", "number"),
  ]),
  action("com.ulanzi.ulanzideck.system.open", { Path: "" }, 1, [field("Path", "program")]),
  action("com.ulanzi.ulanzideck.page.folder", {}, 1),
  action("com.ulanzi.ulanzideck.page.back", {}, 1),
];

function setup(list: unknown = { items: [{ value: "u2", label: "Desktop" }] }, extra: Record<string, unknown> = {}) {
  const doc = sample();
  doc.pages.main.keys["2_0"] = { ...doc.pages.main.keys["1_0"], action: "test.all", param: { source: "u1", sourcename: "Mic", mode: "a", keepme: 1 } };
  doc.pages.main.keys["3_0"] = { ...doc.pages.main.keys["1_0"], action: "some.plugin.action", param: { secretSetting: "x" } };
  const p = profileFile(doc);
  const s = service({
    "GET /api/status": status(), "GET /api/editor/catalog": catalog, "GET /api/editor/list/obs.inputs": list,
    "GET /api/editor/packs": [{ id: "Pack", name: "Nice", icons: [{ id: "one.png", name: "one" }] }],
    "POST /api/editor/icon": { icon: "icons/0123456789abcdef.png" },
    "POST /api/editor/pick": { path: "C:\\tool.exe" },
    ...p.routes, ...extra,
  });
  return { p, s };
}
async function open(slot: string) {
  location.hash = "#keys";
  render(App);
  await settle();
  await fireEvent.click($(`[data-slot="${slot}"]`));
  await settle();
}
const main = (p: ReturnType<typeof profileFile>, slot: string) => p.file.doc.pages.main.keys[slot];
async function save() {
  await fireEvent.click($("#save"));
  await settle();
}
async function put(sel: string, value: string) {
  await fireEvent.change($(sel), { target: { value } });
  await settle();
  await save();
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

const voiceAction = { ...action("com.deckd.voice.demon", {}, 1), group: "voice", name: "Dämon" };

describe("action list", () => {
  it("sorts the actions into their groups in the dropdown", async () => {
    setup(undefined, { "GET /api/editor/catalog": [...catalog, voiceAction] });
    await open("2_0");
    const groups = [...document.querySelectorAll("#s-action optgroup")].map((g) => [g.getAttribute("label"), g.querySelectorAll("option").length]);
    expect(groups).toEqual([["System", 3], ["Voicechanger", 1]]);
  });
});

describe("key settings", () => {
  it("drops the old icon and name when a plugin action takes the key", async () => {
    const clock = { ...action("a.b.clock", {}, 1), group: "plugin:Clock", name: "clock" };
    const { p } = setup(undefined, { "GET /api/editor/catalog": [...catalog, clock] });
    await open("2_0");
    await put("#s-action", "a.b.clock");
    expect(main(p, "2_0")).toMatchObject({ action: "a.b.clock", title: "clock", icons: [] });
    // Unsaved again: only waiting, not an action deckd cannot run.
    await fireEvent.change($("#s-title"), { target: { value: "x" } });
    await settle();
    expect($(".settings").textContent).not.toContain("nicht ausführen");
  });

  it("draws every kind of field from the catalogue", async () => {
    setup();
    await open("2_0");
    for (const f of ["note", "Url", "Path", "Sound", "Hotkey", "mode", "source", "step"]) expect($(`#f-${f}`), f).not.toBeNull();
    expect($<HTMLInputElement>("#f-step").type).toBe("number");
    expect($("#f-mode").tagName).toBe("SELECT");
    expect($("#f-source").tagName).toBe("SELECT");
    expect($<HTMLSelectElement>("#f-source").value).toBe("u1");
  });

  it("writes a chosen list value together with its name", async () => {
    const { p } = setup();
    await open("2_0");
    await put("#f-source", "u2");
    expect(main(p, "2_0").param).toMatchObject({ source: "u2", sourcename: "Desktop", keepme: 1 });
  });

  it("keeps and shows the stored value when the program is not running", async () => {
    const { p } = setup({ items: [], error: "obs" });
    await open("2_0");
    expect($<HTMLInputElement>("#f-source").tagName).toBe("INPUT");
    expect($<HTMLInputElement>("#f-source").value).toBe("u1");
    expect($(".settings").textContent).toContain("OBS");
    await put("#f-source", "typed");
    expect(main(p, "2_0").param.source).toBe("typed");
  });

  it("takes numbers as numbers, chosen files and typed hotkeys", async () => {
    const { p } = setup();
    await open("2_0");
    await put("#f-step", "-5");
    expect(main(p, "2_0").param.step).toBe(-5);
    await fireEvent.click($("#browse-Path"));
    await settle();
    await save();
    expect(main(p, "2_0").param.Path).toBe("C:\\tool.exe");
    await put("#f-Hotkey", "Win+Shift+S");
    await fireEvent.click($("#record-Hotkey"));
    await fireEvent.keyDown($("#record-Hotkey"), { code: "F5", ctrlKey: true });
    await settle();
    await save();
    expect(main(p, "2_0").param.Hotkey).toBe("Ctrl+F5");
  });

  it("shows settings of actions it does not know read-only and keeps them", async () => {
    const { p } = setup();
    await open("3_0");
    expect($(".settings").textContent).toContain("secretSetting");
    expect(document.querySelector(".settings [id^='f-']")).toBeNull();
    await put("#s-title", "Renamed");
    expect(main(p, "3_0").param).toEqual({ secretSetting: "x" });
    expect(main(p, "3_0").title).toBe("Renamed");
  });

  it("writes title, position, size and colour into the key", async () => {
    const { p } = setup();
    await open("1_0");
    await put("#s-title", "Neu");
    await fireEvent.click($("#s-show"));
    await settle();
    await put("#s-align", "top");
    await put("#s-size", "14");
    await put("#s-colour", "#ff0000");
    expect(main(p, "1_0").title).toBe("Neu");
    expect(main(p, "1_0").font).toMatchObject({ ShowTitle: false, Align: "top", Size: 14, Color: 0xff0000 });
    expect(main(p, "1_0").colour).toBe(7);
  });

  it("offers one icon place per state and takes a pack icon", async () => {
    const { p, s } = setup();
    await open("2_0");
    expect(document.querySelectorAll("[data-icon-state]")).toHaveLength(2);
    await fireEvent.click($(`[data-icon-state="1"] .edit`));
    await settle();
    await fireEvent.click($(`[data-pack-icon="one.png"]`));
    await settle();
    expect(s.posts("/api/editor/icon")[0].body).toEqual({ pack: "Pack", id: "one.png" });
    await save();
    expect(main(p, "2_0").icons).toEqual(["", "icons/0123456789abcdef.png"]);
  });

  it("adds an action to an empty key from the list", async () => {
    const { p } = setup();
    await open("2_2");
    await fireEvent.click($(`[data-action="com.ulanzi.ulanzideck.system.open"]`));
    await settle();
    await save();
    expect(main(p, "2_2").action).toBe("com.ulanzi.ulanzideck.system.open");
  });
});

describe("test press", () => {
  it("asks the service to run the key once, not for folders", async () => {
    const { s } = setup(undefined, { "POST /api/editor/press": { ok: true } });
    await open("1_0");
    await fireEvent.click($("#s-test"));
    await settle();
    expect(s.posts("/api/editor/press")[0].body).toEqual({ page: "main", slot: "1_0" });
    await fireEvent.click($(`[data-slot="0_0"]`));
    await settle();
    expect($("#s-test")).toBeNull();
  });
});

describe("answers that arrive late", () => {
  it("writes a chosen file and a chosen icon into the key they were asked for", async () => {
    let release = () => {};
    const late = (v: unknown) => () => new Promise((r) => (release = () => r(v)));
    const { p } = setup(undefined, { "POST /api/editor/pick": late({ path: "C:\late.exe" }), "POST /api/editor/icon": late({ icon: "icons/0123456789abcdef.png" }) });
    await open("1_0");
    await fireEvent.click($("#browse-Path"));
    await fireEvent.click($(`[data-slot="2_0"]`));
    await settle();
    release();
    await settle();
    await save();
    expect(main(p, "1_0").param.Path).toBe("C:\late.exe");
    expect(main(p, "2_0").param.Path).toBeUndefined();

    await fireEvent.click($(`[data-icon-state="1"] .edit`));
    await settle();
    await fireEvent.click($(`[data-pack-icon="one.png"]`));
    await fireEvent.click($(`[data-slot="1_0"]`));
    await settle();
    release();
    await settle();
    await save();
    expect(main(p, "2_0").icons).toEqual(["", "icons/0123456789abcdef.png"]);
    expect(main(p, "1_0").icons).toEqual([]);
  });
});

describe("small things", () => {
  it("shows and keeps the profile's font for a key without its own", async () => {
    const doc = sample();
    doc.font = { Align: "top", Size: 12, ShowTitle: true, Color: 255 };
    doc.pages.main.keys["1_0"].font = undefined as any;
    const p = profileFile(doc);
    service({ "GET /api/status": status(), "GET /api/editor/catalog": catalog, "GET /api/editor/packs": [], ...p.routes });
    await open("1_0");
    expect($<HTMLSelectElement>("#s-align").value).toBe("top");
    expect($<HTMLInputElement>("#s-size").value).toBe("12");
    await fireEvent.click($("#s-show"));
    await settle();
    await save();
    expect(main(p, "1_0").font).toEqual({ Align: "top", Size: 12, ShowTitle: false, Color: 255 });
  });

  it("asks to save before a test press, which runs the saved key", async () => {
    const { s } = setup(undefined, { "POST /api/editor/press": { ok: true } });
    await open("1_0");
    await fireEvent.change($("#s-title"), { target: { value: "new" } });
    await settle();
    expect($<HTMLButtonElement>("#s-test").disabled).toBe(true);
    expect($(".settings").textContent).toContain("Erst speichern");
    await save();
    await fireEvent.click($("#s-test"));
    await settle();
    expect(s.posts("/api/editor/press")).toHaveLength(1);
  });

  it("offers actions on an empty key only, and refuses a drop onto a used one", async () => {
    const { p } = setup();
    await open("1_0");
    expect(document.querySelector(".actions")).toBeNull();
    await fireEvent.drop($(`[data-slot="2_0"]`), { dataTransfer: { getData: () => "action:com.ulanzi.ulanzideck.system.open" } });
    await settle();
    expect($(".deck .refused").textContent).toContain("leere Taste");
    expect($<HTMLButtonElement>("#save").disabled).toBe(true);
    await fireEvent.click($(`[data-slot="2_2"]`));
    await settle();
    await fireEvent.input($("#action-search"), { target: { value: "gibtsnicht" } });
    await settle();
    expect($(".actions").textContent).toContain("Keine Aktion");
    expect(p.file.doc.pages.main.keys["2_2"]).toBeUndefined();
  });

  it("fetches a big pack in small pieces", async () => {
    const icons = Array.from({ length: 60 }, (_, i) => ({ id: `${i}.png`, name: `${i}` }));
    const { s } = setup(undefined, { "GET /api/editor/packs": [{ id: "Big", name: "Big", icons }] });
    await open("1_0");
    await fireEvent.click($(`[data-icon-state="0"] .edit`));
    for (let i = 0; i < 6; i++) await settle();
    const asked = s.posts("/api/editor/icon-data").filter((c) => c.body.pack);
    expect(asked.flatMap((c) => c.body.ids)).toHaveLength(60);
    expect(Math.max(...asked.map((c) => c.body.ids.length))).toBeLessThanOrEqual(24);
  });
});

describe("double and long press tabs", () => {
  const OPEN = "com.ulanzi.ulanzideck.system.open";
  async function choose(sel: string, value: string) {
    await fireEvent.change($(sel), { target: { value } });
    await settle();
  }
  async function tab(id: string) {
    await fireEvent.click($(`#tab-${id}`));
    await settle();
  }

  it("sets an action and its field for a long press, and takes it away again", async () => {
    const { p } = setup();
    await open("1_0");
    const before = { ...main(p, "1_0").param };
    await tab("long");
    await choose("#s-extra", OPEN);
    await save();
    expect(main(p, "1_0").long).toEqual({ action: OPEN, param: { Path: "" } });
    await put("#f-Path", "b.exe");
    expect(main(p, "1_0").long!.param).toEqual({ Path: "b.exe" });
    expect(main(p, "1_0").param).toEqual(before);
    expect($('[data-slot="1_0"] .more')).not.toBeNull();
    expect($('[data-slot="1_0"]').getAttribute("aria-label")).toMatch(/Halten$/);
    await put("#s-extra", "");
    expect("long" in main(p, "1_0")).toBe(false);
    expect($('[data-slot="1_0"] .more')).toBeNull();
  });

  it("keeps an answer that comes late in the tab that asked", async () => {
    const { p } = setup();
    await open("1_0");
    await tab("double");
    await choose("#s-extra", OPEN);
    await fireEvent.click($("#browse-Path"));
    await fireEvent.click($("#tab-press"));
    await settle();
    await save();
    expect(main(p, "1_0").double!.param).toEqual({ Path: "C:\\tool.exe" });
    expect(main(p, "1_0").param.Path).not.toBe("C:\\tool.exe");
  });

  it("starts a newly selected key on the press tab and offers no tabs for a plugin", async () => {
    setup();
    await open("1_0");
    await tab("long");
    await fireEvent.click($('[data-slot="2_0"]'));
    await settle();
    expect($("#tab-press").getAttribute("aria-selected")).toBe("true");
    expect($("#s-extra")).toBeNull();
    await fireEvent.click($('[data-slot="3_0"]'));
    await settle();
    expect($('[role="tablist"].presses')).toBeNull();
  });
});
