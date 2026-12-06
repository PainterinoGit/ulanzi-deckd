import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { resetSession } from "../src/lib/api.svelte";
import { addVoicePages, FOLDER, SLOTS, type Doc } from "../src/lib/doc";
import { service, status } from "./fake";
import { profileFile, sample } from "./sample";

const $ = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
async function settle() {
  await vi.advanceTimersByTimeAsync(0);
  await tick();
}
async function click(sel: string) {
  await fireEvent.click($(sel));
  await settle();
}
const voice = (over: object = {}) => ({
  enabled: false, microphone: "", default_microphone: "{mic}", microphones: [{ value: "{mic}", label: "Mikrofon (VM70)" }],
  cable: true, available: false, monitor: false, active: null,
  mods: [{ id: "demon", name: "Dämon" }, { id: "echo", name: "Echo" }], ...over,
});
async function open(state: () => object, extra: Record<string, unknown> = {}) {
  const s = service({ "GET /api/status": status(), "GET /api/update": { current: "0.1.0", token: false },
    "GET /api/update/progress": { running: false }, "GET /api/voice": () => state(), ...extra });
  location.hash = "#setup";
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

describe("voice changer setup", () => {
  it("shows how to install the cable by hand", async () => {
    await open(() => voice({ cable: false }));
    expect($("#voice-download").getAttribute("href")).toBe("https://www.vb-cable.com");
    expect($("#voice-steps").textContent).toContain("Als Administrator");
    expect($("#s-voice").textContent).toContain("VB-CABLE is a donationware, all participations are welcome.");
    expect($<HTMLInputElement>("#voice-on").disabled).toBe(true);
  });

  it("tries a mod with one click and ends it with the next", async () => {
    let active: string | null = null;
    const s = await open(() => voice({ enabled: true, available: true, active }), { "POST /api/voice/mod": (c: any) => ((active = c.body.mod), { ok: true }) });
    expect($("#voice-mods").textContent).toContain("Dämon");
    await click("#voice-mod-demon");
    expect(s.posts("/api/voice/mod")[0].body).toEqual({ mod: "demon" });
    await vi.advanceTimersByTimeAsync(2000);
    await tick();
    expect($("#voice-mod-demon").getAttribute("aria-pressed")).toBe("true");
    await click("#voice-mod-demon");
    expect(s.posts("/api/voice/mod")[1].body).toEqual({ mod: null });
  });

  it("offers no mod to try while the voice changer is off", async () => {
    await open(() => voice({ enabled: false }));
    expect($<HTMLButtonElement>("#voice-mod-demon").disabled).toBe(true);
  });

  it("moves on by itself once the cable appears", async () => {
    let cable = false;
    await open(() => voice({ cable }));
    expect($("#voice-steps")).not.toBeNull();
    cable = true;
    await vi.advanceTimersByTimeAsync(2000);
    await tick();
    expect($("#voice-steps")).toBeNull();
    expect($<HTMLInputElement>("#voice-on").disabled).toBe(false);
  });

  it("switch is off limits without cable or microphone", async () => {
    await open(() => voice({ default_microphone: "", microphones: [] }));
    expect($<HTMLInputElement>("#voice-on").disabled).toBe(true);
  });

  it("preselects the default microphone and switches on with it", async () => {
    const s = await open(() => voice(), { "POST /api/voice": voice({ enabled: true, microphone: "{mic}" }) });
    expect($<HTMLSelectElement>("#voice-mic").value).toBe("{mic}");
    await click("#voice-on");
    expect(s.posts("/api/voice")[0].body).toEqual({ enabled: true, microphone: "{mic}" });
  });

  it("creates the pages from the setup", async () => {
    const p = profileFile();
    await open(() => voice(), p.routes);
    await click("#voice-page");
    await settle();
    expect(Object.values(p.file.doc.pages).map((x) => x.name)).toContain("Mehr Mods");
    expect($("#voice-page-st").textContent).toContain("angelegt");
  });
});

describe("addVoicePages", () => {
  const actions = (d: Doc, name: string) => {
    const page = Object.values(d.pages).find((p) => p.name === name)!;
    return SLOTS.map((s) => page.keys[s]?.action.replace("com.deckd.voice.", ""));
  };

  it("creates both pages once", () => {
    const next = addVoicePages(sample())!;
    const folder = next.pages.main.keys["2_0"];
    expect([folder.action, folder.title]).toEqual([FOLDER, "Voicechanger"]);
    expect(actions(next, "Voicechanger").slice(1, 12)).toEqual(["normal", "mute", "monitor", "chat", "demon", "chipmunk", "high", "robot", "vocoder", "alien", "megaphone"]);
    expect(next.pages[folder.param.ProfileUUID].keys["2_2"].title).toBe("Mehr Mods");
    expect(actions(next, "Mehr Mods").slice(1, 4)).toEqual(["underwater", "stadium", "echo"]);
    expect(addVoicePages(next)).toBeNull();
  });

  it("no free key: says so", () => {
    const doc = sample();
    for (const s of SLOTS) doc.pages.main.keys[s] ??= doc.pages.main.keys["1_0"];
    expect(addVoicePages(doc)).toBeNull();
  });
});
