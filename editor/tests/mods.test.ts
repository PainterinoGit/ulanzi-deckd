import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { resetSession } from "../src/lib/api.svelte";
import { SLOTS } from "../src/lib/doc";
import { service } from "./fake";
import { profileFile, sample } from "./sample";

const $ = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
async function settle() {
  await vi.advanceTimersByTimeAsync(0);
  await tick();
}
const kobold = { id: "template.kobold", name: "Kobold", blocks: [{ type: "pitch", semitones: 6, character: 1.25 }] };
const hoch = { id: "custom.hoch", name: "Hoch", blocks: [{ type: "pitch", semitones: 5, character: 1 }] };
const library = (over: object = {}) => ({ mods: [hoch], templates: [kobold], skipped: [], limits: { mods: 32, blocks: 6, name: 30 }, ...over });
const voice = (over: object = {}) => ({ enabled: true, available: true, active: null, ...over });

async function open(routes: Record<string, unknown> = {}) {
  const s = service({ "GET /api/mods": library(), "GET /api/voice": voice(), "PUT /api/mods": (c: any) => ({ ...library(), mods: c.body.mods.map((m: any, i: number) => ({ id: `custom.m${i}`, ...m })) }), ...routes });
  location.hash = "#mods";
  render(App);
  await settle();
  return s;
}
async function change(sel: string, value: string, type: "change" | "input" = "change") {
  await fireEvent[type]($(sel), { target: { value } });
  await settle();
}
async function click(sel: string) {
  await fireEvent.click($(sel));
  await settle();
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

describe("own mods", () => {
  it("lists the mods and creates one from a template", async () => {
    await open();
    expect(document.querySelectorAll(".mod-item")).toHaveLength(1);
    await change("#mod-template", "template.kobold");
    expect(document.querySelectorAll(".mod-item")).toHaveLength(2);
    expect($<HTMLInputElement>("#mod-name").value).toBe("Kobold");
    expect($<HTMLButtonElement>("#mod-save").disabled).toBe(false);
  });

  it("edits a block and saves the chain", async () => {
    const s = await open();
    await click(".mod-item");
    await change("#block-0-semitones", "7", "input");
    await click("#mod-save");
    expect(s.posts("/api/mods")[0].body.mods[0].blocks[0]).toEqual({ type: "pitch", semitones: 7, character: 1 });
    expect($<HTMLButtonElement>("#mod-save").disabled).toBe(true);
  });

  it("adds up to six blocks", async () => {
    await open({ "GET /api/mods": library({ mods: [{ ...hoch, blocks: Array(5).fill({ type: "robot" }) }] }) });
    await click(".mod-item");
    await change("#block-add", "echo");
    expect(document.querySelectorAll(".block")).toHaveLength(6);
    expect($<HTMLSelectElement>("#block-add").disabled).toBe(true);
  });

  it("shows what was left out of the file", async () => {
    await open({ "GET /api/mods": library({ skipped: ["Ein Mod wurde übersprungen: unbekannter oder fehlerhafter Baustein."] }) });
    expect($("#mods-skipped").textContent).toContain("übersprungen");
  });

  it("tries only a saved mod and only while the voice changer runs", async () => {
    const s = await open({ "POST /api/voice/mod": { ok: true } });
    await click(".mod-item");
    expect($<HTMLButtonElement>("#mod-try").disabled).toBe(false);
    await click("#mod-try");
    expect(s.posts("/api/voice/mod")[0].body).toEqual({ mod: "custom.hoch" });
    await change("#mod-name", "Höher", "input");
    expect($<HTMLButtonElement>("#mod-try").disabled).toBe(true);
    cleanup();
    await open({ "GET /api/voice": voice({ available: false }) });
    await click(".mod-item");
    expect($<HTMLButtonElement>("#mod-try").disabled).toBe(true);
  });

  it("puts a key on the start page when there is no Voicechanger page", async () => {
    const p = profileFile();
    await open(p.routes);
    await click(".mod-item");
    await click("#mod-key");
    const keys = Object.values(p.file.doc.pages.main.keys);
    expect(keys.some((k) => k.action === "com.deckd.voice.custom.hoch" && k.title === "Hoch")).toBe(true);
    expect($("#mods-st").textContent).toContain("Taste angelegt");
  });

  it("says so when there is no free key", async () => {
    const doc = sample();
    for (const slot of SLOTS) doc.pages.main.keys[slot] ??= doc.pages.main.keys["1_0"];
    const p = profileFile(doc);
    await open(p.routes);
    await click(".mod-item");
    await click("#mod-key");
    expect($("#mods-st").textContent).toContain("keine Taste frei");
  });

  it("copies and deletes a mod", async () => {
    await open();
    await click(".mod-item");
    await click("#mod-copy");
    expect(document.querySelectorAll(".mod-item")).toHaveLength(2);
    expect($<HTMLInputElement>("#mod-name").value).toBe("Hoch (Kopie)");
    await click("#mod-delete");
    expect(document.querySelectorAll(".mod-item")).toHaveLength(1);
  });
});
