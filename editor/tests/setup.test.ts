import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { resetSession } from "../src/lib/api.svelte";
import { service, status } from "./fake";

const $ = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
const shown = (sel: string) => !!$(sel) && !$(sel).closest("[hidden]");
async function settle(ms = 0) {
  await vi.advanceTimersByTimeAsync(ms);
  await tick();
}
async function open() {
  location.hash = "#setup";
  render(App);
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

describe("setup", () => {
  it("shows only the sections the profile uses", async () => {
    service({ "GET /api/status": status({ profile: { obs_keys: 0, clip_key: false } }) });
    await open();
    expect(shown("#s-ulanzi")).toBe(true);
    expect(shown("#s-obs")).toBe(false);
    expect(shown("#s-discord")).toBe(true);
    expect(shown("#s-twitch")).toBe(false);
    expect($("#ulanzi-st").textContent).toContain("My Deck");
  });

  it("keeps the secret in a password field and clears it on login", async () => {
    const s = service({
      "GET /api/status": status(),
      "POST /api/discord/login": { started: true },
      "GET /api/discord/login": { state: "waiting", text: "…" },
    });
    await open();
    const secret = $<HTMLInputElement>("#d-secret");
    expect(secret.type).toBe("password");
    await fireEvent.input($("#d-id"), { target: { value: " 123 " } });
    await fireEvent.input(secret, { target: { value: "s3cret" } });
    await fireEvent.click($("#d-login"));
    await settle();
    expect(s.posts("/api/discord/login")[0].body).toEqual({ client_id: "123", secret: "s3cret" });
    expect(secret.value).toBe("");
    expect(s.calls.every((c) => !c.path.includes("s3cret"))).toBe(true);
  });

  it("does not flip the autostart switch back while it is being changed", async () => {
    let release = (_: unknown) => {};
    service({ "GET /api/status": status(), "POST /api/autostart": () => new Promise((r) => (release = r)) });
    await open();
    const box = $<HTMLInputElement>("#autostart");
    await fireEvent.click(box);
    await settle(4000);
    expect(box.checked).toBe(true);
    release({ autostart: true });
    await settle();
  });

  it("says the page expired when the service is gone", async () => {
    const s = service({ "GET /api/status": status() });
    await open();
    s.state.down = true;
    await settle(2000);
    expect($("#banner")).toBeNull();
    await settle(2000);
    expect($("#banner").textContent).toContain("abgelaufen");
    expect($<HTMLButtonElement>("#done").disabled).toBe(true);
  });

  it("takes the Ulanzi profile over as a new one", async () => {
    const s = service({
      "GET /api/status": status({ status: { profile_source: "own" } }),
      "POST /api/profile/import": { pages: 7, keys: 40, icons: 12, missing: [], backup: true },
    });
    await open();
    expect($("#import-go").textContent).toContain("Erneut übernehmen");
    await fireEvent.click($("#import-go"));
    await settle();
    expect(s.posts("/api/profile/import")).toHaveLength(1);
    expect($("#import-st").textContent).toContain("Übernommen: 7 Seiten, 40 Tasten, 12 Icons.");
  });

  it("takes Ulanzi Studio's plugins over here, only those deckd does not have", async () => {
    const s = service({
      "GET /api/status": status({ status: { profile_source: "own" } }),
      "GET /api/plugins": { installed: [{ id: "a.b" }], ulanzi: [{ id: "u.v", name: "Sysmon", version: "2" }, { id: "a.b", name: "Alpha", version: "1" }] },
      "POST /api/plugins/copy": {},
    });
    await open();
    expect($("#from-ulanzi").textContent).toContain("Sysmon");
    expect($("#from-ulanzi").textContent).not.toContain("Alpha");
    await fireEvent.click($("#from-ulanzi button"));
    await settle();
    expect(s.posts("/api/plugins/copy")[0].body).toEqual({ id: "u.v" });
  });

  it("sends chosen devices and Twitch ID with Done", async () => {
    const s = service({
      "GET /api/status": status({ config: { twitch_client_id: "abc" } }),
      "POST /api/discord/login": { started: true },
      "GET /api/discord/login": { state: "done", text: "jane" },
      "GET /api/discord/devices": [{ id: "1", name: "Headphones", selected: true }, { id: "2", name: "Speakers", selected: false }],
      "POST /api/done": { ok: true, removed: [] },
    });
    await open();
    await fireEvent.input($("#d-id"), { target: { value: "1" } });
    await fireEvent.click($("#d-login"));
    await settle();
    await fireEvent.click($("#done"));
    await settle();
    expect(s.posts("/api/done")[0].body).toEqual({ discord_output_devices: ["Headphones"], twitch_client_id: "abc" });
    expect($("#done-st").textContent).toContain("Gespeichert.");
  });
});

describe("setup drafts", () => {
  it("keeps typed IDs and the login's device choice across views", async () => {
    service({
      "GET /api/status": status(), "GET /api/editor/profile": { source: null }, "GET /api/editor/catalog": [],
      "POST /api/discord/login": { started: true }, "GET /api/discord/login": { state: "done", text: "jane" },
      "GET /api/discord/devices": [{ id: "1", name: "Headphones", selected: true }],
    });
    await open();
    await fireEvent.input($("#t-id"), { target: { value: "tw" } });
    await fireEvent.input($("#d-id"), { target: { value: "dc" } });
    await fireEvent.click($("#d-login"));
    await settle();
    location.hash = "#keys";
    window.dispatchEvent(new HashChangeEvent("hashchange"));
    await settle();
    location.hash = "#setup";
    window.dispatchEvent(new HashChangeEvent("hashchange"));
    await settle();
    expect($<HTMLInputElement>("#t-id").value).toBe("tw");
    expect($<HTMLInputElement>("#d-id").value).toBe("dc");
    expect($("#d-devices").textContent).toContain("Headphones");
    expect($<HTMLInputElement>("#d-secret").value).toBe("");
  });
});

describe("deck off", () => {
  it("is off by default and saves the switch", async () => {
    const s = service({ "GET /api/status": status(), "GET /api/deck": { off: false }, "POST /api/deck": { off: true } });
    await open();
    const box = $<HTMLInputElement>("#deck-off");
    expect(box.checked).toBe(false);
    await fireEvent.click(box);
    await settle();
    expect(s.posts("/api/deck")[0].body).toEqual({ off: true });
    expect($<HTMLInputElement>("#deck-off").checked).toBe(true);
  });
});

describe("mcp", () => {
  it("is off until the user switches it on and then shows how to connect", async () => {
    const exe = "C:\apps\deckd.exe";
    const s = service({ "GET /api/status": status(), "GET /api/mcp": { on: false, exe }, "POST /api/mcp": { on: true, exe } });
    await open();
    const box = $<HTMLInputElement>("#mcp-on");
    expect(box.checked).toBe(false);
    expect($("#mcp-how")).toBeNull();
    await fireEvent.click(box);
    await settle();
    expect(s.posts("/api/mcp")[0].body).toEqual({ on: true });
    expect($("#mcp-how").textContent).toContain(`claude mcp add --scope user deckd -- "${exe}" --mcp`);
  });
});
