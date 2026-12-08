import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import AppSettings from "../src/keys/AppSettings.svelte";
import { resetSession } from "../src/lib/api.svelte";
import { setLanguage, T, t, word } from "../src/lib/i18n";
import { EN } from "../src/lib/i18n.en";
import { service, status } from "./fake";

const $ = <E extends Element = HTMLElement>(s: string) => document.querySelector(s) as E;
async function settle() {
  await vi.advanceTimersByTimeAsync(0);
  await tick();
}

describe("settings dialog", () => {
  beforeEach(() => { vi.useFakeTimers(); resetSession(); });
  afterEach(() => { cleanup(); setLanguage("de"); vi.useRealTimers(); vi.unstubAllGlobals(); });

  const two = { profiles: [{ id: "", name: "Main" }, { id: "1", name: "Stream" }] };

  it("switches the profile and reloads the keys", async () => {
    const s = service({ "GET /api/status": status(), "GET /api/profiles": two, "POST /api/profiles/switch": two });
    const store = { dirty: false, saving: false, load: vi.fn(async () => {}) };
    render(AppSettings, { store: store as any });
    await settle();
    expect($<HTMLInputElement>('[data-profile=""] .use').checked).toBe(true);
    // The active one cannot be switched off.
    await fireEvent.click($('[data-profile=""] .use'));
    expect($<HTMLInputElement>('[data-profile=""] .use').checked).toBe(true);
    expect(s.posts("/api/profiles/switch")).toHaveLength(0);
    await fireEvent.click($('[data-profile="1"] .use'));
    await settle();
    expect(s.posts("/api/profiles/switch")[0].body).toEqual({ id: "1" });
    expect(store.load).toHaveBeenCalled();
    expect($('[data-profile=""] .delete')).toBeNull();
  });

  it("keeps profiles locked while there are unsaved changes", async () => {
    service({ "GET /api/status": status(), "GET /api/profiles": two });
    render(AppSettings, { store: { dirty: true, saving: false } as any });
    await settle();
    expect($<HTMLInputElement>('[data-profile="1"] .use').disabled).toBe(true);
    expect($<HTMLButtonElement>("#settings-import").disabled).toBe(true);
  });

  it("saves the language and translates", async () => {
    const s = service({ "GET /api/status": status(), "GET /api/profiles": two, "POST /api/language": { language: "en" } });
    render(AppSettings, { store: { dirty: false, saving: false } as any });
    await settle();
    await fireEvent.change($("#language"), { target: { value: "en" } });
    await settle();
    expect(s.posts("/api/language")[0].body).toEqual({ language: "en" });
    expect(t("settings")).toBe("Settings");
    expect(word("Zurück")).toBe("Back");
  });

  it("links to Ko-fi and the repository outside the window", () => {
    service({ "GET /api/status": status(), "GET /api/profiles": two });
    render(AppSettings, { store: { dirty: false, saving: false } as any });
    for (const [id, href] of [["#settings-kofi", "https://ko-fi.com/painterino"], ["#settings-repo", "https://github.com/PainterinoGit/ulanzi-deckd"]]) {
      expect([$<HTMLAnchorElement>(id).href, $<HTMLAnchorElement>(id).target]).toEqual([href, "_blank"]);
    }
  });

  it("has every text in both languages", () => {
    expect(Object.keys(EN).sort()).toEqual(Object.keys(T).sort());
  });
});
