// The profile document and every change the editor makes to it. Each function returns a new document and leaves
// the old one alone (undo keeps the old ones); fields the editor does not know travel along untouched.

import { word } from "./i18n";

export type Key = {
  action: string;
  title: string;
  param: Record<string, any>;
  font: Record<string, any>;
  icons: string[];
  double?: Extra;
  long?: Extra;
  [other: string]: any;
};
/** What a double or long press runs. */
export type Extra = { action: string; param: Record<string, any> };
export type Page = { name: string; apps?: string[]; at?: [number, number]; keys: Record<string, Key>; [other: string]: any };
export type WidgetItem = { kind: string; target?: string; zones?: string[]; minutes?: number; device?: string };
export type Clock = { view: "clock" | "date" | "stats" | "background" | "widgets" };
export type Doc = { brightness?: number; clock?: Clock; standby_minutes?: number; standby_picture?: string; clock_background?: string; clock_folder?: string; widgets?: (string | WidgetItem)[]; page_press?: boolean; version: number; name: string; start_page: string; font: Record<string, any>; pages: Record<string, Page>; [other: string]: any };

export type Field = {
  key: string;
  label: string;
  type: "text" | "url" | "program" | "sound" | "hotkey" | "choice" | "list" | "number" | "secret" | "widgets" | "steps";
  options?: { value: string; label: string }[];
  list?: string;
  also?: Record<string, string>;
};
export type Action = { id: string; group: string; name: string; states: number; fields: Field[]; defaults: Record<string, any>; example: Record<string, any>; display: boolean; family?: string; drawn?: { icon: string; title: string } };

export const FOLDER = "com.ulanzi.ulanzideck.page.folder";
export const BACK = "com.ulanzi.ulanzideck.page.back";
/** An action that does nothing: a key that only shows a widget. */
export const NONE = "com.deckd.none";
const WIDGET = "com.deckd.widget.";
/** A widget that takes the press itself (count, start, stop) stays an action; the others only show. */
export const showable = (a: Action): boolean => a.id.startsWith(WIDGET) && !["timer", "stopwatch", "counter"].some((k) => a.id === WIDGET + k);
/** The widget a key shows: its own `shown` setting, or the old widget action it still has. */
export function shownKind(k: Key, catalog: Action[]): string {
  const s = k.param?.shown;
  if (s) return typeof s === "string" ? s : (s.kind ?? "");
  return catalog.some((a) => a.id === k.action && showable(a)) ? k.action.slice(WIDGET.length) : "";
}

// The same rules as catalog.rs: push-to-talk and plugins need the press and the release themselves.
export const carriesExtras = (a?: Action): boolean => !!a && a.id !== "com.buzs.ulanzideck.discord.pushtotalk" && !a.group.startsWith("plugin:") && !a.id.startsWith(WIDGET) && a.id !== "com.deckd.widget";
export const extraOk = (a: Action): boolean => carriesExtras(a) && !a.display && a.id !== "com.deckd.claude.allow" && a.id !== "com.deckd.claude.deny";

/** The wide display, picked in the grid like a key. */
export const SCREEN = "3_2";

/** The 13 keys as "column_row"; the wide display takes the two places after 2_2. */
export const SLOTS = ["0_0", "1_0", "2_0", "3_0", "4_0", "0_1", "1_1", "2_1", "3_1", "4_1", "0_2", "1_2", "2_2"];

function edit(doc: Doc, change: (copy: Doc) => void): Doc {
  const copy = structuredClone(doc);
  change(copy);
  return copy;
}

export function pasteKey(doc: Doc, page: string, slot: string, key: Key): Doc {
  if (!SLOTS.includes(slot)) return doc;
  return edit(doc, (d) => void (d.pages[page].keys[slot] = structuredClone(key)));
}

export function copyKey(doc: Doc, from: { page: string; slot: string }, to: { page: string; slot: string }): Doc {
  const key = doc.pages[from.page]?.keys[from.slot];
  return key ? pasteKey(doc, to.page, to.slot, key) : doc;
}

/** Moves a key on its page; a key already there takes the old place. */
export function moveKey(doc: Doc, page: string, from: string, to: string): Doc {
  if (from === to || !SLOTS.includes(to) || !doc.pages[page]?.keys[from]) return doc;
  return edit(doc, (d) => {
    const keys = d.pages[page].keys;
    const [moved, other] = [keys[from], keys[to]];
    keys[to] = moved;
    if (other) keys[from] = other;
    else delete keys[from];
  });
}

/** One key changed by `change` (on a copy). */
export function updateKey(doc: Doc, page: string, slot: string, change: (key: Key) => void): Doc {
  if (!doc.pages[page]?.keys[slot]) return doc;
  return edit(doc, (d) => change(d.pages[page].keys[slot]));
}

export function deleteKey(doc: Doc, page: string, slot: string): Doc {
  if (!doc.pages[page]?.keys[slot]) return doc;
  return edit(doc, (d) => void delete d.pages[page].keys[slot]);
}

export function newKey(doc: Doc, action: string, title: string, param: Record<string, any>): Key {
  return { action, title, param: structuredClone(param), font: structuredClone(doc.font), icons: [] };
}

export function addKey(doc: Doc, page: string, slot: string, action: Action): Doc {
  return pasteKey(doc, page, slot, newKey(doc, action.id, action.name, action.defaults));
}

/** A folder key and the page it opens, with a Back key on the first place. */
export function addFolder(doc: Doc, page: string, slot: string, name: string, back = word("Zurück")): { doc: Doc; page: string } {
  const id = crypto.randomUUID();
  const next = edit(doc, (d) => {
    d.pages[id] = { name, keys: { "0_0": newKey(doc, BACK, back, {}) } };
    d.pages[page].keys[slot] = newKey(doc, FOLDER, name, { ProfileUUID: id });
  });
  return { doc: next, page: id };
}

const VOICE = "com.deckd.voice.";

/** A folder "Voicechanger" on a free key of the start page, with its page and the subpage "Mehr Mods";
 *  null without a free key or if there is such a page already. */
export function addVoicePages(doc: Doc): Doc | null {
  const slot = SLOTS.find((s) => !doc.pages[doc.start_page].keys[s]);
  if (!slot || Object.values(doc.pages).some((p) => p.name === "Voicechanger")) return null;
  const main = addFolder(doc, doc.start_page, slot, "Voicechanger");
  const fill = (d: Doc, page: string, keys: [string, string][]) =>
    keys.reduce((d, [kind, title], i) => pasteKey(d, page, SLOTS[i + 1], newKey(doc, VOICE + kind, word(title), {})), d);
  const first = fill(main.doc, main.page, [["normal", "Normal"], ["mute", "Mikro stumm"], ["monitor", "Mich hören"], ["chat", "Sounds in Voicechat"],
    ["demon", "Dämon"], ["chipmunk", "Chipmunk"], ["high", "Hohe Stimme"], ["robot", "Roboter"], ["vocoder", "Vocoder"], ["alien", "Alien"], ["megaphone", "Megafon"]]);
  const more = addFolder(first, main.page, SLOTS[12], word("Mehr Mods"));
  return fill(more.doc, more.page, [["underwater", "Unterwasser"], ["stadium", "Stadion"], ["echo", "Echo"]]);
}

export function renamePage(doc: Doc, id: string, name: string): Doc {
  return edit(doc, (d) => void (d.pages[id].name = name));
}

const without = (page: Page, exe: string) => {
  const rest = (page.apps ?? []).filter((a) => a.toLowerCase() !== exe.toLowerCase());
  if (rest.length) page.apps = rest;
  else delete page.apps;
};

/** The deck shows this page while the program is in front; a program has one page. */
export function addApp(doc: Doc, id: string, exe: string): Doc {
  return edit(doc, (d) => {
    Object.values(d.pages).forEach((p) => without(p, exe));
    d.pages[id].apps = [...(d.pages[id].apps ?? []), exe];
  });
}

export function removeApp(doc: Doc, id: string, exe: string): Doc {
  return edit(doc, (d) => without(d.pages[id], exe));
}

/** Removes a page and the folder keys that open it. */
export function deletePage(doc: Doc, id: string): Doc {
  if (id === doc.start_page) throw new Error("the start page stays");
  return edit(doc, (d) => {
    delete d.pages[id];
    for (const page of Object.values(d.pages)) {
      for (const [slot, key] of Object.entries(page.keys)) {
        if (key.action === FOLDER && key.param?.ProfileUUID === id) delete page.keys[slot];
        else dropExtras(key, id);
      }
    }
  });
}

const opens = (press: Extra | undefined, id: string) => press?.action === FOLDER && press.param?.ProfileUUID === id;

/** Removes the double and long press that open this page. */
export function dropExtras(key: Key, id: string) {
  if (opens(key.double, id)) delete key.double;
  if (opens(key.long, id)) delete key.long;
}

/** The pages any press of this key opens. */
export function folderTargets(key: Key): string[] {
  return [key, key.double, key.long].filter((p) => p?.action === FOLDER).map((p) => String(p!.param?.ProfileUUID));
}

const targets = (page: Page) => SLOTS.flatMap((s) => (page.keys[s] ? folderTargets(page.keys[s]) : []));

/** Pages as folders open them, start page first; pages nothing opens come last. */
export function pageTree(doc: Doc): { id: string; depth: number }[] {
  const seen = new Set<string>();
  const out: { id: string; depth: number }[] = [];
  const visit = (id: string, depth: number) => {
    if (seen.has(id) || !doc.pages[id]) return;
    seen.add(id);
    out.push({ id, depth });
    targets(doc.pages[id]).forEach((t) => visit(t, depth + 1));
  };
  visit(doc.start_page, 0);
  Object.keys(doc.pages).sort().forEach((id) => visit(id, 0));
  return out;
}

/** The page whose folder opens `id`, else the start page. */
export function parentOf(doc: Doc, id: string): string {
  return pageTree(doc).map((p) => p.id).find((p) => targets(doc.pages[p]).includes(id)) ?? doc.start_page;
}

/** Equal as data: the order of names does not count (the service writes them sorted). */
function equal(a: any, b: any): boolean {
  if (a === b) return true;
  if (!a || !b || typeof a !== "object" || typeof b !== "object" || Array.isArray(a) !== Array.isArray(b)) return false;
  const names = Object.keys(a);
  return names.length === Object.keys(b).length && names.every((n) => n in b && equal(a[n], b[n]));
}

/** A plugin saved settings: if `theirs` differs from `saved` only in settings of keys, which I did not change
 *  myself, they go into both; otherwise null. */
export function mergeParams(saved: Doc, mine: Doc, theirs: Doc): { saved: Doc; mine: Doc } | null {
  const rest = structuredClone(theirs);
  const taken: [string, string, Key][] = [];
  for (const [page, p] of Object.entries(rest.pages ?? {})) {
    for (const [slot, key] of Object.entries(p.keys ?? {})) {
      const old = saved.pages[page]?.keys[slot];
      if (!old || old.action !== key.action || equal(old.param, key.param)) continue;
      const own = mine.pages[page]?.keys[slot];
      if (!own || own.action !== key.action || !(equal(own.param, old.param) || equal(own.param, key.param))) return null;
      taken.push([page, slot, structuredClone(key)]);
      key.param = old.param;
    }
  }
  if (!equal(rest, saved)) return null;
  if (mine === saved) return { saved: theirs, mine: theirs };
  const next = taken.length ? edit(mine, (d) => taken.forEach(([page, slot, key]) => void (d.pages[page].keys[slot].param = key.param))) : mine;
  return { saved: theirs, mine: next };
}

const folderKeys = (doc: Doc) => Object.values(doc.pages).flatMap((p) => Object.values(p.keys).filter((k) => k.action === FOLDER));

/** The page the clock display opens: by the title of a folder key, else by the page's name (as the service does). */
export function clockPage(doc: Doc, name: string): string | undefined {
  const key = folderKeys(doc).find((k) => k.title === name);
  const id = key ? String(key.param?.ProfileUUID) : Object.keys(doc.pages).find((p) => doc.pages[p].name === name);
  return id && doc.pages[id] ? id : undefined;
}

/** What the clock's folder can be: every folder key, and the pages no folder key opens. */
export function clockChoices(doc: Doc): string[] {
  const keys = folderKeys(doc);
  const opened = new Set(keys.map((k) => String(k.param?.ProfileUUID)));
  const lone = Object.entries(doc.pages).filter(([id]) => id !== doc.start_page && !opened.has(id)).map(([, p]) => p.name);
  return [...keys.map((k) => k.title), ...lone];
}
