import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { resetSession } from "../src/lib/api.svelte";
import { groupName } from "../src/lib/i18n";
import { service, status } from "./fake";

const $ = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
async function settle() {
  await vi.advanceTimersByTimeAsync(0);
  await tick();
}
async function click(sel: string) {
  await fireEvent.click($(sel));
  await settle();
}
const plugin = (over: object = {}) => ({ id: "a.b", folder: "a.ulanziPlugin", name: "Alpha", version: "1.0.0", enabled: false, state: null, memory: null, problem: null, actions: 2, ...over });
const view = (over: object = {}) => ({ installed: [plugin()], ulanzi: [], node: true, job: { source: "", id: "", running: false, error: null }, ...over });
const entry = (over: object = {}) => ({ source: "ulanzi", id: "x.y", folder: null, name: "After Effects", author: "Ulanzi", description: "Ebenen", version: "1.0", size: "600KB", ...over });
const catalogue = (entries: object[], failed: string[] = []) => ({ loading: false, entries, failed });

async function open(state: () => object, list = catalogue([entry()])) {
  const ok = () => ({});
  const s = service({ "GET /api/status": status(), "GET /api/plugins": () => state(), "GET /api/plugins/catalogue": list,
    "POST /api/plugins/enable": ok, "POST /api/plugins/remove": ok, "POST /api/plugins/install": ok, "POST /api/plugins/node": ok, "POST /api/plugins/copy": ok });
  location.hash = "#plugins";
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

describe("plugins view", () => {
  it("asks before switching a plugin on and sends nothing on cancel", async () => {
    const s = await open(() => view());
    await click("#on-a\\.b");
    expect($("#plugin-ask").textContent).toContain("fremder Programmcode");
    expect($("#plugin-ask").textContent).toContain("Einstellungen");
    await click("#ask-no");
    expect(s.posts("/api/plugins/enable")).toEqual([]);
    expect($<HTMLInputElement>("#on-a\\.b").checked).toBe(false);
    await click("#on-a\\.b");
    await click("#ask-yes");
    expect(s.posts("/api/plugins/enable")[0].body).toEqual({ id: "a.b", on: true });
  });

  it("switches off without asking and shows state and memory", async () => {
    const s = await open(() => view({ installed: [plugin({ enabled: true, state: "running", memory: 52 * 1048576 })] }));
    expect($("#installed").textContent).toContain("52 MB");
    await click("#on-a\\.b");
    expect(s.posts("/api/plugins/enable")[0].body).toEqual({ id: "a.b", on: false });
  });

  it("says what an HTML plugin costs, also before switching it on", async () => {
    await open(() => view({ installed: [plugin({ html: true })], node: false }));
    expect($("#installed").textContent).toContain("HTML");
    expect($("#installed").textContent).toContain("ca. 100 MB");
    expect($("#get-node")).toBeNull();
    await click("#on-a\\.b");
    expect($("#plugin-ask").textContent).toContain("fremder Programmcode");
    expect($("#plugin-ask").textContent).toContain("ca. 100 MB");
  });

  it("says why a plugin does not start", async () => {
    await open(() => view({ installed: [plugin({ enabled: true, state: "failed", reason: "the WebView2 runtime is missing" })] }));
    expect(document.body.textContent).toContain("Grund: the WebView2 runtime is missing");
  });

  it("shows the browser's memory and the sum of all plugins", async () => {
    await open(() => view({ browser: 120 * 1048576, installed: [plugin({ enabled: true, html: true, state: "running", memory: 0 }),
      plugin({ id: "c.d", folder: "c", name: "Beta", enabled: true, state: "running", memory: 50 * 1048576 })] }));
    expect($("#memory").textContent).toContain("Plugins zusammen: 170 MB");
    expect($("#memory").textContent).toContain("Plugin-Browser: 120 MB");
    expect($("#installed").textContent).toContain("Läuft im Plugin-Browser");
    expect($("#installed").textContent).not.toContain("Läuft · 0 MB");
  });

  it("says why HTML plugins cannot run without WebView2", async () => {
    await open(() => view({ webview: false, installed: [plugin({ html: true })] }));
    expect($("main").textContent).toContain("WebView2");
  });

  it("searches the catalogue and names the source of each entry", async () => {
    const s = await open(() => view(), catalogue([entry(), entry({ source: "community", id: "c", name: "Discord" })]));
    expect($("#found").textContent).toContain("Community");
    await fireEvent.input($("#plugin-search"), { target: { value: "after" } });
    await settle();
    expect($("#found").textContent).toContain("After Effects");
    expect($("#found").textContent).toContain("Ulanzi");
    expect($("#found").textContent).not.toContain("Discord");
    await click("#found button");
    expect(s.posts("/api/plugins/install")[0].body).toEqual({ source: "ulanzi", id: "x.y" });
  });

  it("names a source that did not answer", async () => {
    await open(() => view(), catalogue([entry()], ["community"]));
    expect($("#discover").textContent).toContain("Community Store antwortet nicht");
  });

  it("offers no second install, only an update to a newer version", async () => {
    const at = (version: string) => catalogue([entry({ id: "a.b", version })]);
    await open(() => view(), at("1.0"));
    expect($("#found button")).toBeNull();
    expect($("#found").textContent).toContain("Installiert");
    cleanup();
    await open(() => view(), at("1.2"));
    expect($("#found button").textContent).toContain("Aktualisieren");
  });

  it("asks before removing", async () => {
    const s = await open(() => view());
    await click("#remove-a\\.b");
    expect(s.posts("/api/plugins/remove")).toEqual([]);
    await click("#ask-yes");
    expect(s.posts("/api/plugins/remove")[0].body).toEqual({ id: "a.b" });
  });

  it("offers Node.js when there is none and Ulanzi Studio's plugins for copying", async () => {
    const s = await open(() => view({ node: false, ulanzi: [{ id: "u.v", name: "Sysmon", version: "2" }, { id: "a.b", name: "Alpha", version: "1" }] }));
    await click("#get-node");
    expect(s.posts("/api/plugins/node").length).toBe(1);
    expect($("#from-ulanzi").textContent).toContain("Sysmon");
    expect($("#from-ulanzi").textContent).not.toContain("Alpha");
  });

  it("calls a plugin's action group by the plugin's name", () => {
    expect(groupName("plugin:Alpha")).toBe("Alpha");
    expect(groupName("voice")).toBe("Voicechanger");
  });
});
