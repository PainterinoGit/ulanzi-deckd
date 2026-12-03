import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { resetSession } from "../src/lib/api.svelte";
import { service, status } from "./fake";

const $ = <T extends Element = HTMLElement>(sel: string) => document.querySelector(sel) as T;
async function settle(ms = 0) {
  await vi.advanceTimersByTimeAsync(ms);
  await tick();
}
async function open(profile: unknown) {
  const s = service({ "GET /api/status": status(), "GET /api/editor/profile": profile, "PUT /api/editor/profile": { rev: "2" } });
  location.hash = "#setup";
  render(App);
  await settle();
  return s;
}
const own = (extra: object = {}) => ({ source: "own", rev: "1", doc: { version: 1, name: "n", start_page: "a", font: {}, pages: { a: { name: "Main", keys: {} } }, ...extra } });

beforeEach(() => {
  vi.useFakeTimers();
  resetSession();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("device settings", () => {
  it("shows the profile's values and saves changes", async () => {
    const s = await open(own({ brightness: 55 }));
    expect($<HTMLInputElement>("#brightness").value).toBe("55");
    expect($<HTMLSelectElement>("#clock-view").value).toBe("clock");
    expect($<HTMLInputElement>("#hours12").checked).toBe(false);
    await fireEvent.change($("#brightness"), { target: { value: "30" } });
    await fireEvent.change($("#clock-view"), { target: { value: "stats" } });
    await fireEvent.click($("#hours12"));
    await fireEvent.click($("#save"));
    await settle();
    const doc = s.posts("/api/editor/profile")[0].body.doc;
    expect([doc.brightness, doc.clock]).toEqual([30, { view: "stats", hours12: true }]);
  });

  it("is not offered before deckd has its own profile", async () => {
    await open({ source: "ulanzi" });
    expect($("#s-device")).toBeNull();
  });
});
