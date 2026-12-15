import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { resetSession } from "../src/lib/api.svelte";
import { resetUpdate } from "../src/lib/update.svelte";
import { service, status } from "./fake";

const $ = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
async function settle() {
  await vi.advanceTimersByTimeAsync(0);
  await tick();
}
async function open(routes: Record<string, unknown>) {
  const s = service({ "GET /api/status": status(), "GET /api/update": { current: "0.1.0", token: false }, ...routes });
  location.hash = "#setup";
  render(App);
  await settle();
  return s;
}
async function click(sel: string) {
  await fireEvent.click($(sel));
  await settle();
}

beforeEach(() => {
  vi.useFakeTimers();
  resetSession();
  resetUpdate();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("updates", () => {
  it("offers a new version and installs it with one click", async () => {
    const idle = { running: false, done: 0, total: 0, speed: 0, installed: null, error: null };
    const s = await open({ "GET /api/update/progress": idle, "POST /api/update/check": { latest: "0.2.0" },
      "POST /api/update/install": { started: true }, "POST /api/update/finish": { ok: true } });
    expect($("#s-update").textContent).toContain("0.1.0");
    expect($("#update-install")).toBeNull();
    await click("#update-check");
    expect($("#update-install").textContent).toContain("0.2.0");
    s.routes["GET /api/update/progress"] = { ...idle, running: true, done: 3 * 1048576, total: 12 * 1048576, speed: 1.5 * 1048576 };
    await click("#update-install");
    expect(s.posts("/api/update/install")).toHaveLength(1);
    expect($<HTMLProgressElement>("#update-bar").value).toBe(3 * 1048576);
    expect($("#update-st").textContent).toContain("25 %");
    expect($("#update-st").textContent).toContain("3.0 / 12.0 MB");
    expect($("#update-st").textContent).toContain("1.5 MB/s");
    s.routes["GET /api/update/progress"] = { ...idle, done: 12 * 1048576, total: 12 * 1048576, installed: "0.2.0" };
    await vi.advanceTimersByTimeAsync(600);
    await settle();
    expect(s.posts("/api/update/finish")).toHaveLength(1);
    expect($("#update-bar")).toBeNull();
    expect($("#update-st").textContent).toContain("startet neu");
  });

  it("says why a download failed", async () => {
    const idle = { running: false, done: 0, total: 0, speed: 0, installed: null, error: null };
    const s = await open({ "GET /api/update/progress": idle, "POST /api/update/check": { latest: "0.2.0" }, "POST /api/update/install": { started: true } });
    await click("#update-check");
    s.routes["GET /api/update/progress"] = { ...idle, error: "checksum" };
    await click("#update-install");
    expect($("#update-st").textContent).toContain("checksum");
    expect(s.posts("/api/update/finish")).toHaveLength(0);
    expect($<HTMLButtonElement>("#update-install").disabled).toBe(false);
  });

  it("says that it is up to date, or why it cannot tell", async () => {
    const s = await open({ "POST /api/update/check": { latest: null } });
    await click("#update-check");
    expect($("#update-st").textContent).toContain("aktuell");
    s.routes["POST /api/update/check"] = [500, { error: "private" }];
    await click("#update-check");
    expect($("#update-st").textContent).toContain("private");
  });

  it("asks in a popup once per version: later is remembered, now installs", async () => {
    const idle = { running: false, done: 0, total: 0, speed: 0, installed: null, error: null };
    const s = await open({ "GET /api/update": { current: "0.1.0", latest: "0.2.0", check: true, later: "" }, "GET /api/update/progress": idle,
      "POST /api/update/later": { current: "0.1.0", latest: "0.2.0", check: true, later: "0.2.0" }, "POST /api/update/install": { started: true } });
    expect($("#update-ask").textContent).toContain("0.2.0");
    await click("#ask-later");
    expect(s.posts("/api/update/later")).toHaveLength(1);
    expect($("#update-ask")).toBeNull();
    resetUpdate();
    s.routes["GET /api/update"] = { current: "0.1.0", latest: "0.3.0", check: true, later: "0.2.0" };
    cleanup();
    render(App);
    await settle();
    expect($("#update-ask").textContent).toContain("0.3.0");
    await click("#ask-install");
    expect(s.posts("/api/update/install")).toHaveLength(1);
  });

  it("never asks while checking is off, and the switch is saved", async () => {
    const s = await open({ "GET /api/update": { current: "0.1.0", latest: "0.2.0", check: false, later: "" },
      "POST /api/update/setting": { current: "0.1.0", latest: "0.2.0", check: true, later: "" } });
    expect($("#update-ask")).toBeNull();
    expect($<HTMLInputElement>("#update-auto").checked).toBe(false);
    await click("#update-auto");
    expect(s.calls.find((c) => c.path === "/api/update/setting")?.body).toEqual({ check: true });
    expect($("#update-ask")).not.toBeNull();
  });
});
