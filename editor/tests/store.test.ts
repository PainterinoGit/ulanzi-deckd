import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetSession } from "../src/lib/api.svelte";
import { renamePage } from "../src/lib/doc";
import { createStore } from "../src/lib/store.svelte";
import { service } from "./fake";
import { profileFile } from "./sample";

beforeEach(resetSession);
afterEach(() => vi.unstubAllGlobals());
const names = (s: ReturnType<typeof createStore>) => s.doc!.pages.sub.name;

async function loaded(p = profileFile()) {
  const f = service(p.routes);
  const s = createStore();
  await s.load();
  return { p, f, s, rename: (n: string) => s.change(renamePage(s.doc!, "sub", n)) };
}

describe("store", () => {
  it("writes nothing until saved", async () => {
    const { p, f, s, rename } = await loaded();
    expect(s.dirty).toBe(false);
    rename("a");
    rename("b");
    expect([s.dirty, p.file.doc.pages.sub.name, f.posts("/api/editor/profile").length]).toEqual([true, "Sub", 0]);
    await s.save();
    expect([s.dirty, p.file.doc.pages.sub.name, f.posts("/api/editor/profile").length]).toEqual([false, "b", 1]);
  });

  it("discards back to the saved file", async () => {
    const { s, rename } = await loaded();
    rename("a");
    await s.discard();
    expect([names(s), s.dirty, s.canUndo]).toEqual(["Sub", false, false]);
  });

  it("is clean again when undone, and redoes", async () => {
    const { s, rename } = await loaded();
    rename("a");
    s.undo();
    expect([names(s), s.dirty]).toEqual(["Sub", false]);
    s.redo();
    expect([names(s), s.dirty]).toEqual(["a", true]);
  });

  it("keeps changes made while a save is on its way and saves them next time", async () => {
    const p = profileFile();
    let release = () => {};
    const put = p.routes["PUT /api/editor/profile"];
    p.routes["PUT /api/editor/profile"] = (c: any) => new Promise((r) => (release = () => r(put(c)))) as any;
    const { s, rename } = await loaded(p);
    rename("a");
    const first = s.save();
    expect((window as any).__deckdBusy).toBe(true);
    rename("b");
    await new Promise((r) => setTimeout(r));
    release();
    await first;
    expect([p.file.doc.pages.sub.name, names(s), s.dirty, (window as any).__deckdBusy]).toEqual(["a", "b", true, false]);
  });

  it("shows a change made elsewhere when there is nothing of its own to lose", async () => {
    const { p, s } = await loaded();
    await s.check();
    expect(s.conflict).toBe(false);
    p.byHand((d) => (d.pages.sub.name = "hand"));
    await s.check();
    expect([names(s), s.conflict, s.external]).toEqual(["hand", true, false]);
  });

  it("keeps unsaved changes when the file changes elsewhere, and asks", async () => {
    const { p, s, rename } = await loaded();
    rename("mine");
    p.byHand((d) => (d.pages.sub.name = "hand"));
    await s.check();
    expect([names(s), s.external]).toEqual(["mine", true]);
    await s.save();
    expect(p.file.doc.pages.sub.name, "a plain save never overwrites").toBe("hand");
    expect([names(s), s.external, s.dirty]).toEqual(["mine", true, true]);
    await s.overwrite();
    expect([p.file.doc.pages.sub.name, s.external, s.dirty]).toEqual(["mine", false, false]);
  });

  it("can give up its changes for the other ones", async () => {
    const { p, s, rename } = await loaded();
    rename("mine");
    p.byHand((d) => (d.pages.sub.name = "hand"));
    await s.check();
    await s.discard();
    expect([names(s), s.external, s.dirty]).toEqual(["hand", false, false]);
  });

  it("keeps the change and shows why when saving is refused", async () => {
    const { f, s, rename } = await loaded();
    f.routes["PUT /api/editor/profile"] = [400, { error: "bad document" }];
    rename("x");
    await s.save();
    expect([names(s), s.error, s.dirty]).toEqual(["x", "bad document", true]);
  });

  it("falls back to the start page when the open page is deleted", async () => {
    const { p, s } = await loaded();
    s.open("sub");
    p.byHand((d) => delete d.pages.sub);
    await s.check();
    expect(s.page).toBe("main");
  });

  it("knows when there is only the Ulanzi profile", async () => {
    service({ "GET /api/editor/profile": { source: "ulanzi" } });
    const s = createStore();
    await s.load();
    expect([s.source, s.doc, s.dirty]).toEqual(["ulanzi", null, false]);
  });
});

describe("a plugin saves", () => {
  const plugin = (n: string) => (d: any) => void (d.pages.main.keys["1_0"].param = { Path: n });
  const path = (d: any) => d.pages.main.keys["1_0"].param.Path;

  it("is taken quietly, unsaved edits and undo included", async () => {
    const { p, s, rename } = await loaded();
    rename("a");
    p.byHand(plugin("plugin"));
    await s.check();
    expect([s.external, s.conflict, s.dirty, names(s), path(s.doc)]).toEqual([false, false, true, "a", "plugin"]);
    s.undo();
    expect([s.dirty, path(s.doc)]).toEqual([false, "plugin"]);
  });

  it("twice before my save does not stop it", async () => {
    const p = profileFile();
    const put = p.routes["PUT /api/editor/profile"] as any;
    let n = 0;
    p.routes["PUT /api/editor/profile"] = (c: any) => {
      if (n++ < 2) p.byHand(plugin("p" + n));
      return put(c);
    };
    const { s, rename } = await loaded(p);
    rename("a");
    await s.save();
    expect([s.external, s.dirty, p.file.doc.pages.sub.name, path(p.file.doc)]).toEqual([false, false, "a", "p2"]);
  });

  it("just before my save does not stop it", async () => {
    const { p, s, rename } = await loaded();
    rename("a");
    p.byHand(plugin("plugin"));
    await s.save();
    expect([s.external, s.dirty, p.file.doc.pages.sub.name, path(p.file.doc)]).toEqual([false, false, "a", "plugin"]);
  });
});
