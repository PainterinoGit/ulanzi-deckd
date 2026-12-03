import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { resetSession } from "../src/lib/api.svelte";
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
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("updates", () => {
  it("offers a new version and installs it with one click", async () => {
    const s = await open({ "POST /api/update/check": { latest: "0.2.0" }, "POST /api/update/install": { ok: true, version: "0.2.0" } });
    expect($("#s-update").textContent).toContain("0.1.0");
    expect($("#update-install")).toBeNull();
    await click("#update-check");
    expect($("#update-install").textContent).toContain("0.2.0");
    await click("#update-install");
    expect(s.posts("/api/update/install")).toHaveLength(1);
    expect($("#update-st").textContent).toContain("startet neu");
  });

  it("says that it is up to date, or why it cannot tell", async () => {
    const s = await open({ "POST /api/update/check": { latest: null } });
    await click("#update-check");
    expect($("#update-st").textContent).toContain("aktuell");
    s.routes["POST /api/update/check"] = [500, { error: "private" }];
    await click("#update-check");
    expect($("#update-st").textContent).toContain("private");
  });

  it("stores a token and forgets what was typed", async () => {
    const s = await open({ "POST /api/update/token": { token: true } });
    await fireEvent.input($("#update-token"), { target: { value: "github_pat_x" } });
    await click("#update-token-save");
    expect(s.posts("/api/update/token")[0].body).toEqual({ token: "github_pat_x" });
    expect($<HTMLInputElement>("#update-token").value).toBe("");
    expect($("#update-token-remove")).not.toBeNull();
  });
});
