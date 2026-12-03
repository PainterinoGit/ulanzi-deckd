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
  for (let i = 0; i < 8; i++) {
    await vi.advanceTimersByTimeAsync(0);
    await tick();
  }
}
async function click(sel: string) {
  await fireEvent.click($(sel));
  await settle();
}
async function choose(value: string) {
  await fireEvent.change($("#pack"), { target: { value } });
  await settle();
}
const pack = (id: string, name: string, kind: string, hidden = false) => ({ id, name, kind, hidden, icons: [{ id: "one.png", name: "one" }] });
const options = () => [...document.querySelectorAll("#pack option")].map((o) => (o as HTMLOptionElement).value);

function setup(packs = [pack("u:Obs", "OBS Pack", "ulanzi")], extra: Record<string, unknown> = {}) {
  const doc = sample();
  doc.pages.main.keys["2_0"] = { ...structuredClone(doc.pages.main.keys["1_0"]), action: "test.two", icons: [] };
  const p = profileFile(doc);
  const s = service({
    "GET /api/status": status(), "GET /api/editor/catalog": [action("test.two", {}, 2)],
    "GET /api/editor/packs": packs, "GET /api/editor/online": [], "GET /api/editor/library": { running: false, bytes: 0, error: null, added: null },
    "POST /api/editor/icon": { icon: "icons/0123456789abcdef.png" },
    ...p.routes, ...extra,
  });
  return { p, s };
}
async function open() {
  location.hash = "#keys";
  render(App);
  await settle();
  await click(`[data-slot="2_0"]`);
  await click(`[data-icon-state="0"] .edit`);
}
async function add(what: "file" | "folder") {
  await click("#add");
  await click(`#add-${what}`);
}
const ops = (s: ReturnType<typeof setup>["s"]) => s.posts("/api/editor/library").map((c) => c.body);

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

describe("icon library", () => {
  it("links a folder and selects it", async () => {
    const { s } = setup(undefined, { "POST /api/editor/library": { added: "f:1", packs: [pack("u:Obs", "OBS Pack", "ulanzi"), pack("f:1", "mine", "folder")] } });
    await open();
    expect($("#add-folder")).toBeNull();
    await add("folder");
    expect(ops(s)).toEqual([{ op: "add-folder" }]);
    expect($<HTMLSelectElement>("#pack").value).toBe("f:1");
    expect($("#pack-delete").textContent).toContain("Ordner entfernen");
  });

  it("shows a Ulanzi pack as it is, and hides and shows it", async () => {
    const { s } = setup(undefined, { "POST /api/editor/library": { packs: [pack("u:Obs", "OBS Pack", "ulanzi", true)] } });
    await open();
    expect($("#pack-delete")).toBeNull();
    expect($("#pack-take")).toBeNull();
    await click("#pack-hide");
    expect(ops(s)).toEqual([{ op: "hide", pack: "u:Obs" }]);
    expect(options()).toEqual(["all"]);
    expect(document.querySelectorAll("[data-pack-icon]")).toHaveLength(0);
    s.routes["POST /api/editor/library"] = { packs: [pack("u:Obs", "OBS Pack", "ulanzi")] };
    await click(`[data-hidden="u:Obs"] button`);
    expect(ops(s)[1]).toEqual({ op: "show", pack: "u:Obs" });
    expect(options()).toContain("u:Obs");
  });

  it("deletes an own pack only after asking", async () => {
    const { s } = setup([pack("o:Obs", "OBS Pack", "own")], { "POST /api/editor/library": { packs: [] } });
    await open();
    await click("#pack-delete");
    expect(ops(s)).toEqual([]);
    await click("#pack-delete-yes");
    expect(ops(s)).toEqual([{ op: "remove", pack: "o:Obs" }]);
    expect($<HTMLSelectElement>("#pack").value).toBe("all");
  });

  it("adds a pack file through the add button and selects it", async () => {
    const { s } = setup(undefined, { "POST /api/editor/library": { added: "o:New", packs: [pack("o:New", "New", "own")] } });
    await open();
    await add("file");
    expect(ops(s)).toEqual([{ op: "add-file" }]);
    expect($("#add-file")).toBeNull();
    expect($<HTMLSelectElement>("#pack").value).toBe("o:New");
  });

  it("puts an added picture on the state being edited", async () => {
    const { p } = setup(undefined, { "POST /api/editor/library": { icon: "icons/aaaaaaaaaaaaaaaa.png" } });
    await open();
    await add("file");
    await click("#save");
    expect(p.file.doc.pages.main.keys["2_0"].icons).toEqual(["icons/aaaaaaaaaaaaaaaa.png"]);
  });

  it("opens the editor of a state by clicking its icon", async () => {
    setup();
    location.hash = "#keys";
    render(App);
    await settle();
    await click(`[data-slot="2_0"]`);
    expect($(`[data-icon-state="1"] .edit`).textContent).toContain("Bearbeiten");
    await click(`[data-icon-state="1"] button.preview`);
    expect($(".picker")).not.toBeNull();
    expect($(`[data-icon-state="1"]`).classList.contains("editing")).toBe(true);
    expect($(`[data-icon-state="0"]`).classList.contains("editing")).toBe(false);
  });

  it("loads a pack from GitHub with progress, then lists it", async () => {
    const { s } = setup(undefined, { "POST /api/editor/library": { added: null, packs: [] } });
    await open();
    await click("#tab-download");
    expect($("a[href^='https://marketplace.elgato.com/']")).not.toBeNull();
    expect($("a[href^='https://ugc.ulanzistudio.com/']")).not.toBeNull();
    await fireEvent.input($("#repo-url"), { target: { value: "https://github.com/o/icons" } });
    s.routes["GET /api/editor/library"] = { running: true, bytes: 3 * 1048576, error: null, added: null };
    await click("#repo-go");
    expect(ops(s)).toEqual([{ op: "github", url: "https://github.com/o/icons" }]);
    expect($(".repo progress")).not.toBeNull();
    expect($(".repo").textContent).toContain("3.0 MB");
    s.routes["GET /api/editor/library"] = { running: false, bytes: 4, error: null, added: "o:icons" };
    s.routes["GET /api/editor/packs"] = [pack("o:icons", "icons", "own")];
    await vi.advanceTimersByTimeAsync(1100);
    await settle();
    expect($(".repo progress")).toBeNull();
    await click("#tab-library");
    expect($<HTMLSelectElement>("#pack").value).toBe("o:icons");
    const before = s.calls.length;
    await vi.advanceTimersByTimeAsync(5000);
    expect(s.calls.slice(before).filter((c) => c.path === "/api/editor/library")).toHaveLength(0);
  });

  it("shows why a pack was not loaded", async () => {
    setup(undefined, { "POST /api/editor/library": [400, { error: "expected an address" }] });
    await open();
    await click("#tab-download");
    await fireEvent.input($("#repo-url"), { target: { value: "x" } });
    await click("#repo-go");
    expect($(".picker").textContent).toContain("expected an address");
  });

  it("takes an icon dragged onto either state and stays open", async () => {
    const { s, p } = setup();
    await open();
    const held: Record<string, string> = {};
    const dataTransfer = { setData: (k: string, v: string) => (held[k] = v), getData: (k: string) => held[k] ?? "", get types() { return Object.keys(held); } };
    await fireEvent.dragStart($(`[data-pack-icon="one.png"]`), { dataTransfer });
    await fireEvent.drop($(`[data-icon-state="1"]`), { dataTransfer });
    await settle();
    expect(s.posts("/api/editor/icon")[0].body).toEqual({ pack: "u:Obs", id: "one.png" });
    expect($(".picker")).not.toBeNull();
    await fireEvent.dragStart($(`[data-pack-icon="one.png"]`), { dataTransfer });
    await fireEvent.drop($(`[data-icon-state="0"]`), { dataTransfer });
    await settle();
    expect($(".picker")).not.toBeNull();
    await click("#save");
    expect(p.file.doc.pages.main.keys["2_0"].icons).toEqual(["icons/0123456789abcdef.png", "icons/0123456789abcdef.png"]);
  });

  it("never sends what a drop from outside carries", async () => {
    const { s } = setup();
    await open();
    const forged = JSON.stringify({ online: false, body: { file: "C:/secret.png" } });
    await fireEvent.drop($(`[data-icon-state="1"]`), { dataTransfer: { types: ["application/x-deckd-icon"], getData: () => forged } });
    await settle();
    expect(s.posts("/api/editor/icon")).toHaveLength(0);
  });

  it("forgets a drag that ended", async () => {
    const { s } = setup();
    await open();
    const dataTransfer = { types: ["application/x-deckd-icon"], setData: () => {}, getData: () => "1" };
    await fireEvent.dragStart($(`[data-pack-icon="one.png"]`), { dataTransfer });
    await fireEvent.dragEnd($(`[data-pack-icon="one.png"]`), { dataTransfer });
    await fireEvent.drop($(`[data-icon-state="1"]`), { dataTransfer });
    await settle();
    expect(s.posts("/api/editor/icon")).toHaveLength(0);
  });

  it("ignores anything else dropped on a state", async () => {
    const { s } = setup();
    await open();
    await fireEvent.drop($(`[data-icon-state="1"]`), { dataTransfer: { types: ["text/plain"], getData: () => "" } });
    await settle();
    expect(s.posts("/api/editor/icon")).toHaveLength(0);
  });
});
