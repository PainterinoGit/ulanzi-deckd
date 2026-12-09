// Where the page cards sit and which keys link which pages. All of it from the document, nothing measured.

import { BACK, clockPage, deleteKey, dropExtras, FOLDER, folderTargets, newKey, pageTree, pasteKey, SLOTS, updateKey, type Doc } from "./doc";

export type At = [number, number];
export type Link = { page: string; slot: string; to: string };

export const CARD = { w: 196, h: 150 };
const STEP = { x: 232, y: 174 };
const PER_COLUMN = 4;

const covers = (a: At, b: At) => Math.abs(a[0] - b[0]) < CARD.w && Math.abs(a[1] - b[1]) < CARD.h;

/** The folder tree as columns: the start page left, each level further right, unopened pages under the start page. */
function tree(doc: Doc): Record<string, At> {
  const levels: string[][] = [];
  let roots = 0;
  for (const { id, depth } of pageTree(doc)) {
    if (depth === 0) roots++;
    (levels[roots > 1 ? 0 : depth] ??= []).push(id);
  }
  const out: Record<string, At> = {};
  let column = 0;
  for (const level of levels) {
    level.forEach((id, i) => (out[id] = [(column + Math.floor(i / PER_COLUMN)) * STEP.x, (i % PER_COLUMN) * STEP.y]));
    column += Math.ceil(level.length / PER_COLUMN);
  }
  return out;
}

/** Every page's place: the saved one, else its tree place, moved down until it covers no other card. */
export function layout(doc: Doc): Record<string, At> {
  const out: Record<string, At> = {};
  for (const [id, page] of Object.entries(doc.pages)) if (page.at) out[id] = page.at;
  for (const [id, [x, start]] of Object.entries(tree(doc))) {
    if (out[id]) continue;
    let y = start;
    while (Object.values(out).some((other) => covers(other, [x, y]))) y += STEP.y;
    out[id] = [x, y];
  }
  return out;
}

/** Saves every card's place, so a later link does not shuffle the others. */
export function moveCard(doc: Doc, id: string, to: At): Doc {
  const copy = structuredClone(doc);
  for (const [page, at] of Object.entries({ ...layout(doc), [id]: to })) copy.pages[page].at = [Math.round(at[0]), Math.round(at[1])];
  return copy;
}

export function arrange(doc: Doc): Doc {
  if (!Object.values(doc.pages).some((p) => p.at)) return doc;
  const copy = structuredClone(doc);
  for (const page of Object.values(copy.pages)) delete page.at;
  return copy;
}

export function links(doc: Doc): Link[] {
  return pageTree(doc).flatMap(({ id }) =>
    SLOTS.flatMap((slot) => {
      const key = doc.pages[id].keys[slot];
      const opened = new Set(key ? folderTargets(key) : []);
      return [...opened].filter((to) => doc.pages[to]).map((to) => ({ page: id, slot, to }));
    }),
  );
}

/** Takes the line away: a folder key goes, as it is nothing without its page; else only the extras behind the line. */
export function unlink(doc: Doc, page: string, slot: string, to: string): Doc {
  const key = doc.pages[page]?.keys[slot];
  if (key?.action === FOLDER && key.param?.ProfileUUID === to) return deleteKey(doc, page, slot);
  return updateKey(doc, page, slot, (k) => dropExtras(k, to));
}

export function link(doc: Doc, page: string, slot: string, to: string, back: string): { doc: Doc; result: "linked" | "noBack" | "used" | "none" } {
  const key = doc.pages[page]?.keys[slot];
  if (page === to || !doc.pages[to] || !SLOTS.includes(slot) || (key?.action === FOLDER && key.param?.ProfileUUID === to)) return { doc, result: "none" };
  if (key && key.action !== FOLDER) return { doc, result: "used" };
  const next = pasteKey(doc, page, slot, key ? { ...key, param: { ...key.param, ProfileUUID: to } } : newKey(doc, FOLDER, doc.pages[to].name, { ProfileUUID: to }));
  return withBack(next, to, back);
}

/** The page gets a Back key unless it is the start page, has one, or is full. */
function withBack(doc: Doc, to: string, back: string): { doc: Doc; result: "linked" | "noBack" } {
  if (to === doc.start_page || Object.values(doc.pages[to].keys).some((k) => k.action === BACK)) return { doc, result: "linked" };
  const free = SLOTS.find((s) => !doc.pages[to].keys[s]);
  if (!free) return { doc, result: "noBack" };
  return { doc: pasteKey(doc, to, free, newKey(doc, BACK, back, {})), result: "linked" };
}

/** Lets the line that leaves `page`/`slot` for `from` end at `to` instead. */
export function retarget(doc: Doc, page: string, slot: string, from: string, to: string, back: string): { doc: Doc; result: "linked" | "noBack" | "none" } {
  const key = doc.pages[page]?.keys[slot];
  if (!key || page === to || from === to || !doc.pages[to] || folderTargets(key).includes(to)) return { doc, result: "none" };
  const own = key.action === FOLDER && key.param?.ProfileUUID === from;
  const next = updateKey(doc, page, slot, (k) => {
    if (own) {
      k.param.ProfileUUID = to;
      if (k.title === doc.pages[from]?.name) k.title = doc.pages[to].name;
    }
    for (const press of [k.double, k.long]) if (press?.action === FOLDER && press.param?.ProfileUUID === from) press.param.ProfileUUID = to;
  });
  return withBack(next, to, back);
}

/** Moves a folder key that opens `to` onto an empty key, on any page. "used" when that key is taken. */
export function moveLink(doc: Doc, from: { page: string; slot: string }, at: { page: string; slot: string }): { doc: Doc; result: "moved" | "used" | "none" } {
  const key = doc.pages[from.page]?.keys[from.slot];
  if (!key || !doc.pages[at.page] || !SLOTS.includes(at.slot) || (from.page === at.page && from.slot === at.slot)) return { doc, result: "none" };
  if (doc.pages[at.page].keys[at.slot]) return { doc, result: "used" };
  return { doc: pasteKey(deleteKey(doc, from.page, from.slot), at.page, at.slot, key), result: "moved" };
}

/** The clock opens a folder by its key's title, else by the page's name (as the service does). */
export function setClock(doc: Doc, to: string): Doc {
  const key = Object.values(doc.pages).flatMap((p) => Object.values(p.keys)).find((k) => k.action === FOLDER && k.param?.ProfileUUID === to);
  // shortcut: two folder keys with one title are told apart by the service's first match, not here.
  return { ...doc, clock_folder: key?.title || doc.pages[to].name };
}

/** The page the clock display opens; `fallback` is deckd.toml's folder name until the profile names one. */
export const clockTarget = (doc: Doc, fallback: string) => clockPage(doc, doc.clock_folder || fallback);
