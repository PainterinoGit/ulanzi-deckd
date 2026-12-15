import { describe, expect, it } from "vitest";
import { addApp, removeApp } from "../src/lib/doc";
import { addFolder, addKey, copyKey, deleteKey, deletePage, moveKey, pageTree, renamePage, SLOTS } from "../src/lib/doc";
import { mergeParams, updateKey as changed } from "../src/lib/doc";
import { carriesExtras, extraOk, FOLDER, NONE, parentOf, shownKind, showable } from "../src/lib/doc";
import { sample as base } from "./sample";
import { action, sample } from "./sample";

describe("document operations", () => {
  it("gives a program to one page only", () => {
    const a = addApp(sample(), "sub", "Photoshop.exe");
    expect(a.pages.sub.apps).toEqual(["Photoshop.exe"]);
    const other = addFolder(a, "main", "2_2", "Other");
    const b = addApp(other.doc, other.page, "photoshop.exe");
    expect(b.pages[other.page].apps).toEqual(["photoshop.exe"]);
    expect("apps" in b.pages.sub).toBe(false);
    expect("apps" in removeApp(b, other.page, "photoshop.exe").pages[other.page]).toBe(false);
  });

  it("offers the 13 keys, never the display", () => {
    expect(SLOTS).toHaveLength(13);
    expect(SLOTS).not.toContain("3_2");
    expect(SLOTS).not.toContain("4_2");
  });

  it("moves a key and swaps when the target is used", () => {
    const d = sample();
    const m = moveKey(d, "main", "1_0", "2_2");
    expect(Object.keys(m.pages.main.keys).sort()).toEqual(["0_0", "2_2"]);
    const s = moveKey(d, "main", "0_0", "1_0");
    expect(s.pages.main.keys["1_0"].title).toBe("Sub");
    expect(s.pages.main.keys["0_0"].title).toBe("Pad");
    expect(d.pages.main.keys["1_0"].title).toBe("Pad");
    expect(moveKey(d, "main", "2_2", "0_0")).toBe(d);
    expect(moveKey(d, "main", "0_0", "3_2")).toBe(d);
  });

  it("copies and deletes keys, keeping unknown fields", () => {
    const d = sample();
    const c = copyKey(d, { page: "main", slot: "1_0" }, { page: "sub", slot: "2_0" });
    expect(c.pages.sub.keys["2_0"]).toEqual(d.pages.main.keys["1_0"]);
    c.pages.sub.keys["2_0"].param.Path = "other";
    expect(d.pages.main.keys["1_0"].param.Path).toBe("notepad");
    expect(c.pages.sub.keys["2_0"].colour).toBe(7);
    const x = deleteKey(d, "main", "1_0");
    expect(x.pages.main.keys["1_0"]).toBeUndefined();
    expect(x.later).toEqual({ keep: true });
  });

  it("makes a new key from the catalogue", () => {
    const d = addKey(sample(), "main", "2_2", action("com.ulanzi.ulanzideck.system.open", { Path: "" }, 1));
    const k = d.pages.main.keys["2_2"];
    expect(k).toMatchObject({ action: "com.ulanzi.ulanzideck.system.open", param: { Path: "" }, title: "Name", icons: [] });
    expect(k.font).toEqual(d.font);
    expect(k.font).not.toBe(d.font);
  });

  it("makes a folder with its page and a Back key", () => {
    const { doc, page } = addFolder(sample(), "main", "2_2", "Games");
    expect(page).toMatch(/^[0-9a-f-]{36}$/);
    expect(doc.pages.main.keys["2_2"]).toMatchObject({ action: "com.ulanzi.ulanzideck.page.folder", title: "Games", param: { ProfileUUID: page } });
    expect(doc.pages[page].name).toBe("Games");
    expect(doc.pages[page].keys["0_0"].action).toBe("com.ulanzi.ulanzideck.page.back");
  });

  it("renames and deletes pages, never the start page", () => {
    const d = sample();
    expect(renamePage(d, "sub", "Neu").pages.sub.name).toBe("Neu");
    const x = deletePage(d, "sub");
    expect(x.pages.sub).toBeUndefined();
    expect(x.pages.main.keys["0_0"]).toBeUndefined();
    expect(x.pages.main.keys["1_0"]).toBeDefined();
    expect(() => deletePage(d, "main")).toThrow();
  });

  it("lists pages as a tree, loose pages last", () => {
    const d = sample();
    d.pages.loose = { name: "Loose", keys: {} };
    d.pages.sub.keys["1_0"] = { ...d.pages.main.keys["0_0"], param: { ProfileUUID: "main" } };
    expect(pageTree(d).map((p) => [p.id, p.depth])).toEqual([["main", 0], ["sub", 1], ["loose", 0]]);
  });
});

describe("mergeParams", () => {
  const saved = base();
  const set = (d: typeof saved, v: Record<string, unknown>) => changed(d, "main", "1_0", (k) => void (k.param = v));
  const theirs = JSON.parse(JSON.stringify(set(saved, { Path: "plugin" })));

  it("mergeParams takes a plugin's save and keeps my other edits", () => {
    const mine = changed(saved, "main", "1_0", (k) => void (k.title = "mine"));
    const r = mergeParams(saved, mine, theirs)!;
    expect(r.saved).toEqual(theirs);
    expect(r.mine.pages.main.keys["1_0"]).toMatchObject({ title: "mine", param: { Path: "plugin" } });
    const clean = mergeParams(saved, saved, theirs)!;
    expect(clean.mine).toBe(clean.saved);
  });

  it("mergeParams refuses other differences", () => {
    const title = changed(theirs, "main", "1_0", (k) => void (k.title = "theirs"));
    const action = changed(theirs, "main", "1_0", (k) => void (k.action = "other"));
    const gone = structuredClone(theirs);
    delete gone.pages.main.keys["1_0"];
    for (const t of [title, action, gone, { ...theirs, brightness: 1 }]) expect(mergeParams(saved, saved, t)).toBeNull();
  });

  it("mergeParams keeps my own edit of the same param", () => {
    expect(mergeParams(saved, set(saved, { Path: "mine" }), theirs)).toBeNull();
    const gone = structuredClone(saved);
    delete gone.pages.main.keys["1_0"];
    expect(mergeParams(saved, gone, theirs)).toBeNull();
  });
});

describe("double and long press", () => {
  const long = { action: FOLDER, param: { ProfileUUID: "deep" } };
  /** "deep" is opened only by a long press on the program key. */
  const doc = () => {
    const d = sample();
    d.pages.deep = { name: "Deep", keys: {} };
    d.pages.sub.keys["1_0"] = { ...d.pages.main.keys["1_0"], long };
    return d;
  };

  it("follows a folder that only a long press opens", () => {
    expect(pageTree(doc())).toContainEqual({ id: "deep", depth: 2 });
    expect(parentOf(doc(), "deep")).toBe("sub");
  });

  it("takes only the extra away with its page", () => {
    const d = deletePage(doc(), "deep");
    expect(d.pages.sub.keys["1_0"].title).toBe("Pad");
    expect("long" in d.pages.sub.keys["1_0"]).toBe(false);
  });

  it("knows who may have them", () => {
    const entry = (id: string, more = {}) => ({ ...action(id, {}, 1), ...more });
    for (const id of [FOLDER, "com.ulanzi.ulanzideck.system.open"]) {
      expect([carriesExtras(entry(id)), extraOk(entry(id))]).toEqual([true, true]);
    }
    expect(extraOk(entry("com.buzs.ulanzideck.discord.pushtotalk"))).toBe(false);
    expect(carriesExtras(entry("com.buzs.ulanzideck.discord.pushtotalk"))).toBe(false);
    expect(extraOk(entry("com.deckd.claude.allow"))).toBe(false);
    expect(extraOk(entry("com.deckd.claude.deny"))).toBe(false);
    const cpu = entry("com.ulanzi.ulanzistudio.sysmon.cpu", { display: true });
    expect([carriesExtras(cpu), extraOk(cpu)]).toEqual([true, false]);
    const plugin = entry("com.example.plugin.x", { group: "plugin:Example" });
    expect([carriesExtras(plugin), extraOk(plugin), carriesExtras(undefined)]).toEqual([false, false, false]);
  });

  it("keeps display and function of a key apart", () => {
    const entry = (id: string) => action(id, {}, 1);
    const moon = entry("com.deckd.widget.moon"), timer = entry("com.deckd.widget.timer");
    const cat = [moon, timer, entry(NONE)];
    expect([showable(moon), showable(timer), showable(entry(NONE))]).toEqual([true, false, false]);
    // The press tabs belong to keys with a function: not to widget actions, but to "no function" with a widget shown.
    expect([carriesExtras(moon), carriesExtras(timer), carriesExtras(entry("com.deckd.widget")), carriesExtras(entry(NONE))]).toEqual([false, false, false, true]);
    const key = (act: string, param: Record<string, any>) => ({ action: act, title: "", param, font: {}, icons: [] });
    expect(shownKind(key(NONE, { shown: "playing" }), cat)).toBe("playing");
    expect(shownKind(key("x", { shown: { kind: "countdown", target: "t" } }), cat)).toBe("countdown");
    expect(shownKind(key(moon.id, {}), cat)).toBe("moon");
    expect([shownKind(key(timer.id, {}), cat), shownKind(key(NONE, {}), cat)]).toEqual(["", ""]);
  });
});
