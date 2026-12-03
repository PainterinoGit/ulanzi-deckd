// The document being edited: loaded from the service, saved after every change, one save at a time.
import { api } from "./api.svelte";
import type { Doc } from "./doc";

export function createStore() {
  let source = $state<"own" | "ulanzi" | null | undefined>(undefined);
  // Raw: documents are never changed in place, only replaced.
  let doc = $state.raw<Doc | null>(null);
  let page = $state("");
  let conflict = $state(false);
  let error = $state("");
  let saving = $state(false);
  let past = $state.raw<Doc[]>([]);
  let future = $state.raw<Doc[]>([]);
  let rev = "";
  let dirty = false;
  let running: Promise<void> | null = null;

  function show(next: Doc | null) {
    doc = next;
    if (next && !next.pages[page]) page = next.start_page;
  }

  function take(v: any) {
    source = v.source ?? null;
    rev = v.rev ?? "";
    error = v.error ?? "";
    past = [];
    future = [];
    show(v.doc ?? null);
  }

  async function load() {
    take((await api("GET", "/api/editor/profile")).data);
  }

  /** The window waits for this before it ends. */
  function busy(on: boolean) {
    saving = on;
    (window as any).__deckdBusy = on;
  }

  async function writeAll() {
    busy(true);
    try {
      while (dirty) {
        dirty = false;
        const r = await api("PUT", "/api/editor/profile", { rev, doc });
        if (r.status === 200) {
          rev = r.data.rev;
          error = "";
        } else if (r.status === 409) {
          // Changed by hand or by a take-over: theirs stays, ours is gone, and we say so.
          dirty = false;
          conflict = true;
          await load();
        } else {
          error = r.data.error || String(r.status);
        }
      }
    } catch (e: any) {
      error = e.message || String(e);
    } finally {
      busy(false);
      running = null;
    }
  }

  function save(): Promise<void> {
    dirty = true;
    return (running ??= writeAll());
  }

  return {
    get source() { return source; },
    get doc() { return doc; },
    get page() { return page; },
    get conflict() { return conflict; },
    get error() { return error; },
    get saving() { return saving; },
    get canUndo() { return past.length > 0; },
    get canRedo() { return future.length > 0; },
    load,
    /** Resolves once everything changed so far is saved (or refused). */
    settled: () => running ?? Promise.resolve(),
    open(id: string) {
      if (doc?.pages[id]) page = id;
    },
    change(next: Doc): Promise<void> {
      if (!doc || next === doc) return Promise.resolve();
      past = [...past.slice(-99), doc];
      future = [];
      conflict = false;
      show(next);
      return save();
    },
    undo(): Promise<void> {
      const back = past.at(-1);
      if (!back || !doc) return Promise.resolve();
      past = past.slice(0, -1);
      future = [...future, doc];
      show(back);
      return save();
    },
    redo(): Promise<void> {
      const again = future.at(-1);
      if (!again || !doc) return Promise.resolve();
      future = future.slice(0, -1);
      past = [...past, doc];
      show(again);
      return save();
    },
    /** The regular look for changes made elsewhere. */
    async check() {
      if (running) return;
      const seen = rev;
      const v = (await api("GET", "/api/editor/profile")).data;
      if (running || rev !== seen || (v.rev ?? "") === rev && (v.source ?? null) === source) return;
      const had = !!doc;
      take(v);
      if (had) conflict = true;
    },
  };
}

export type Store = ReturnType<typeof createStore>;
