import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetSession } from "../src/lib/api.svelte";
import { renamePage } from "../src/lib/doc";
import { createStore } from "../src/lib/store.svelte";
import { service } from "./fake";
import { profileFile, sample } from "./sample";

beforeEach(resetSession);
afterEach(() => vi.unstubAllGlobals());
const names = (s: ReturnType<typeof createStore>) => s.doc!.pages.sub.name;

describe("store", () => {
  it("saves quick changes in order without conflicting with itself", async () => {
    const p = profileFile();
    const s0 = service(p.routes);
    const s = createStore();
    await s.load();
    const done = [s.change(renamePage(s.doc!, "sub", "a"))];
    done.push(s.change(renamePage(s.doc!, "sub", "b")));
    done.push(s.change(renamePage(s.doc!, "sub", "c")));
    await Promise.all(done);
    expect(p.file.doc.pages.sub.name).toBe("c");
    expect(s.conflict).toBe(false);
    expect(s0.posts("/api/editor/profile").length).toBeLessThan(4);
  });

  it("reloads and says so when the file changed meanwhile", async () => {
    const p = profileFile();
    service(p.routes);
    const s = createStore();
    await s.load();
    p.byHand((d) => (d.pages.sub.name = "hand"));
    await s.change(renamePage(s.doc!, "sub", "mine"));
    expect(s.conflict).toBe(true);
    expect(names(s)).toBe("hand");
    expect(p.file.doc.pages.sub.name).toBe("hand");
    expect(s.canUndo).toBe(false);
  });

  it("notices a hand edit on its regular look", async () => {
    const p = profileFile();
    service(p.routes);
    const s = createStore();
    await s.load();
    await s.check();
    expect(s.conflict).toBe(false);
    p.byHand((d) => (d.pages.sub.name = "hand"));
    await s.check();
    expect([names(s), s.conflict]).toEqual(["hand", true]);
  });

  it("saves the old document again on undo, and redoes", async () => {
    const p = profileFile();
    service(p.routes);
    const s = createStore();
    await s.load();
    await s.change(renamePage(s.doc!, "sub", "new"));
    await s.undo();
    expect(p.file.doc.pages.sub.name).toBe("Sub");
    await s.redo();
    expect(p.file.doc.pages.sub.name).toBe("new");
    expect(s.conflict).toBe(false);
  });

  it("keeps the change and shows why when saving is refused", async () => {
    const p = profileFile();
    const f = service(p.routes);
    f.routes["PUT /api/editor/profile"] = [400, { error: "bad document" }];
    const s = createStore();
    await s.load();
    await s.change(renamePage(s.doc!, "sub", "x"));
    expect([names(s), s.error]).toEqual(["x", "bad document"]);
  });

  it("falls back to the start page when the open page is deleted", async () => {
    const p = profileFile();
    service(p.routes);
    const s = createStore();
    await s.load();
    s.open("sub");
    expect(s.page).toBe("sub");
    p.byHand((d) => delete d.pages.sub);
    await s.check();
    expect(s.page).toBe("main");
  });

  it("tells the window while a save is still on its way", async () => {
    const p = profileFile();
    let release = () => {};
    const f = service(p.routes);
    const put = f.routes["PUT /api/editor/profile"] as (c: any) => unknown;
    f.routes["PUT /api/editor/profile"] = (c: any) => new Promise((r) => (release = () => r(put(c))));
    const s = createStore();
    await s.load();
    const saved = s.change(renamePage(s.doc!, "sub", "x"));
    expect((window as any).__deckdBusy).toBe(true);
    await new Promise((r) => setTimeout(r));
    release();
    await saved;
    expect((window as any).__deckdBusy).toBe(false);
  });

  it("knows when there is only the Ulanzi profile", async () => {
    service({ "GET /api/editor/profile": { source: "ulanzi" } });
    const s = createStore();
    await s.load();
    expect([s.source, s.doc]).toEqual(["ulanzi", null]);
  });
});
