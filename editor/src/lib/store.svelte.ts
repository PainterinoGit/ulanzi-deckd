// The document being edited: loaded from the service, written back only when the user saves.
import { api } from "./api.svelte";
import { mergeParams, type Doc } from "./doc";

export function createStore() {
  let source = $state<"own" | "ulanzi" | null | undefined>(undefined);
  // Raw: documents are never changed in place, only replaced.
  let doc = $state.raw<Doc | null>(null);
  /** The document as the file has it: anything else is unsaved. */
  let saved = $state.raw<Doc | null>(null);
  let page = $state("");
  /** The file changed elsewhere and the new content was taken. */
  let conflict = $state(false);
  /** The file changed elsewhere while there are unsaved changes: the user decides. */
  let external = $state(false);
  let error = $state("");
  let saving = $state(false);
  let past = $state.raw<Doc[]>([]);
  let future = $state.raw<Doc[]>([]);
  let rev = "";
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
    external = false;
    saved = v.doc ?? null;
    show(saved);
  }

  const read = async () => (await api("GET", "/api/editor/profile")).data;

  /** Takes settings a plugin saved into the file without bothering the user; false if more has changed. */
  function merge(v: any): boolean {
    if (!doc || !saved || !v.doc || (v.source ?? null) !== source) return false;
    const merged = mergeParams(saved, doc, v.doc);
    if (!merged) return false;
    // Undo must not bring old plugin settings back.
    const follow = (d: Doc) => mergeParams(saved!, d, v.doc)?.mine ?? d;
    past = past.map(follow);
    future = future.map(follow);
    rev = v.rev;
    saved = merged.saved;
    show(merged.mine);
    return true;
  }

  /** The window waits for this before it ends. */
  function busy(on: boolean) {
    saving = on;
    (window as any).__deckdBusy = on;
  }

  async function write() {
    let sent = doc;
    busy(true);
    try {
      let r = await api("PUT", "/api/editor/profile", { rev, doc: sent });
      // A plugin may save again while the first try is on its way.
      for (let tries = 0; r.status === 409 && tries < 3 && merge(await read()); tries++) {
        sent = doc;
        r = await api("PUT", "/api/editor/profile", { rev, doc: sent });
      }
      if (r.status === 200) {
        rev = r.data.rev;
        saved = sent;
        error = "";
        external = false;
      } else if (r.status === 409) {
        external = true;
      } else {
        error = r.data.error || String(r.status);
      }
    } catch (e: any) {
      error = e.message || String(e);
    } finally {
      busy(false);
      running = null;
    }
  }

  function save(): Promise<void> {
    if (running) return running;
    if (!doc || doc === saved) return Promise.resolve();
    return (running = write());
  }

  return {
    get source() { return source; },
    get doc() { return doc; },
    get page() { return page; },
    get dirty() { return doc !== saved; },
    get conflict() { return conflict; },
    get external() { return external; },
    get error() { return error; },
    get saving() { return saving; },
    get canUndo() { return past.length > 0; },
    get canRedo() { return future.length > 0; },
    async load() {
      take(await read());
    },
    save,
    /** Saves over what changed elsewhere: only after the user said so. */
    async overwrite() {
      rev = (await read()).rev ?? "";
      await save();
    },
    /** Back to what the file has now. */
    async discard() {
      take(await read());
      conflict = false;
    },
    open(id: string) {
      if (doc?.pages[id]) page = id;
    },
    /** `more` continues the last step (a held key), so one undo takes it all back. */
    change(next: Doc, more = false) {
      if (!doc || next === doc) return;
      if (!more || !past.length) past = [...past.slice(-99), doc];
      future = [];
      conflict = false;
      show(next);
    },
    undo() {
      const back = past.at(-1);
      if (!back || !doc) return;
      past = past.slice(0, -1);
      future = [...future, doc];
      show(back);
    },
    redo() {
      const again = future.at(-1);
      if (!again || !doc) return;
      future = future.slice(0, -1);
      past = [...past, doc];
      show(again);
    },
    /** The regular look for changes made elsewhere. */
    async check() {
      if (running) return;
      const seen = rev;
      const v = await read();
      if (running || rev !== seen || ((v.rev ?? "") === rev && (v.source ?? null) === source)) return;
      if (merge(v)) return;
      if (doc !== saved) {
        external = true;
        return;
      }
      const had = !!doc;
      take(v);
      if (had) conflict = true;
    },
  };
}

export type Store = ReturnType<typeof createStore>;
