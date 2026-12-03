<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { api } from "../lib/api.svelte";
  import { t } from "../lib/i18n";
  import Downloads from "./Downloads.svelte";
  import { endDrag, startDrag } from "./drag";
  import Import from "./Import.svelte";
  import type { Job, OnlineSet } from "./online";

  let { at, onpick, onclose }: { at: string; onpick: (ref: string, at: string) => void; onclose: () => void } = $props();
  type Pack = { id: string; name: string; kind: "ulanzi" | "own" | "folder"; hidden: boolean; icons: { id: string; name: string }[] };
  let packs = $state.raw<Pack[]>([]);
  let sets = $state.raw<OnlineSet[]>([]);
  let tab = $state<"library" | "download">("library");
  let chosen = $state("all");
  let search = $state("");
  let pictures = $state<Record<string, string>>({});
  let error = $state("");
  let confirming = $state(false), adding = $state(false);
  let fg = $state("#ffffff"), bg = $state("#000000"), bgOn = $state(false);
  const back = $derived(bgOn ? bg : "");

  // Names of the online sets, asked for one by one when first needed.
  // Raw: thousands of names per set, only ever replaced whole.
  let names = $state.raw<Record<string, string[]>>({});
  let offline = $state<Record<string, string>>({});
  const asked = new Set<string>();

  const matches = (name: string) => name.toLowerCase().includes(search.trim().toLowerCase());
  /** The online sets the current choice and search reach into. Downloaded ones cost no network. */
  const reached = $derived(sets.filter((s) => chosen === `online:${s.id}` || (chosen === "all" && (s.installed || search.trim().length >= 2))));
  const online = $derived(reached.flatMap((s) =>
    (names[s.id] ?? []).filter(matches).slice(0, chosen === "all" ? Math.floor(48 / reached.length) : 48).map((id) => ({ set: s.id, id }))));
  // Not hundreds of pictures at once: the search narrows them down.
  const shown = $derived(packs.filter((p) => !p.hidden));
  const mine = $derived(shown.find((p) => p.id === chosen));
  const local = $derived(shown.filter((p) => chosen === "all" || chosen === p.id)
    .flatMap((p) => p.icons.filter((i) => matches(i.name)).map((i) => ({ pack: p.id, ...i }))).slice(0, 120 - online.length));
  const selected = $derived(sets.find((s) => chosen === `online:${s.id}`));
  const reason = $derived(reached.map((s) => offline[s.id]).find(Boolean));
  const key = (set: string, id: string) => `${set}/${id}|${fg}|${back}`;

  async function refresh() {
    const r = await api("GET", "/api/editor/online");
    if (r.status === 200 && Array.isArray(r.data)) sets = r.data;
  }
  onMount(() => {
    api("GET", "/api/editor/packs").then((r) => {
      packs = Array.isArray(r.data) ? r.data : [];
      const first = packs.find((p) => !p.hidden);
      if (first && chosen === "all") chosen = first.id;
    }).catch(() => {});
    refresh().catch(() => {});
    askJob().catch(() => {});
  });
  // Progress is asked for only while something downloads.
  $effect(() => {
    if (!sets.some((s) => s.running)) return;
    const timer = setTimeout(() => refresh().catch(() => (sets = [...sets])), 1000);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    for (const s of reached) {
      if (asked.has(s.id)) continue;
      asked.add(s.id);
      api("POST", "/api/editor/online-index", { set: s.id }).then((r) => {
        if (r.status === 200) {
          names = { ...names, [s.id]: r.data.icons };
          delete offline[s.id];
        } else offline[s.id] = r.data.error || String(r.status);
      }).catch(() => asked.delete(s.id));
    }
  });
  function pickSource() {
    confirming = false;
    // Choosing a source again is the retry.
    for (const id of Object.keys(offline)) {
      asked.delete(id);
      delete offline[id];
    }
  }

  // A few at a time: the service answers one request after the other, saves must get through.
  async function fetchPictures(from: string, ids: string[], stale: () => boolean) {
    for (let i = 0; i < ids.length && !stale(); i += 24) {
      const r = await api("POST", "/api/editor/icon-data", { pack: from, ids: ids.slice(i, i + 24) });
      for (const [id, url] of Object.entries(r.data)) pictures[`${from}/${id}`] = url as string;
    }
  }
  async function fetchOnline(set: string, ids: string[], colours: { fg: string; bg: string }, stale: () => boolean) {
    for (let i = 0; i < ids.length && !stale() && !offline[set]; i += 8) {
      const r = await api("POST", "/api/editor/online-data", { set, ids: ids.slice(i, i + 8), ...colours });
      const got = r.status === 200 ? Object.entries(r.data) : [];
      // Nothing at all: offline. One timeout is enough, until the source is chosen again.
      if (!got.length) {
        offline[set] = r.data.error || t("noPreviews");
        return;
      }
      for (const [id, url] of got) pictures[`${set}/${id}|${colours.fg}|${colours.bg}`] = url as string;
    }
  }
  $effect(() => {
    const locals = local, remotes = online, colours = { fg, bg: back };
    let over = false;
    const stale = () => over;
    untrack(async () => {
      for (const from of new Set(locals.map((i) => i.pack)))
        await fetchPictures(from, locals.filter((i) => i.pack === from && !(`${from}/${i.id}` in pictures)).map((i) => i.id), stale);
      for (const set of new Set(remotes.map((i) => i.set)))
        await fetchOnline(set, remotes.filter((i) => i.set === set && !(`${set}/${i.id}|${colours.fg}|${colours.bg}` in pictures)).map((i) => i.id), colours, stale);
    }).catch(() => {});
    return () => (over = true);
  });

  async function add(path: string, body: object, [where, done]: readonly [string, (ref: string, at: string) => void] = [at, onpick]) {
    error = "";
    const r = await api("POST", path, body);
    if (r.status === 200) done(r.data.icon, where);
    else error = t("problem", r.data.error || r.status);
  }
  let job = $state.raw<Job>({ running: false, bytes: 0, error: null, added: null });
  async function askJob() {
    const r = await api("GET", "/api/editor/library");
    if (r.status !== 200) return;
    const finished = job.running && !r.data.running;
    job = r.data;
    if (finished && job.added) {
      packs = (await api("GET", "/api/editor/packs")).data;
      chosen = job.added;
    }
  }
  $effect(() => {
    if (!job.running) return;
    const timer = setTimeout(() => askJob().catch(() => (job = { ...job })), 1000);
    return () => clearTimeout(timer);
  });
  async function fromGitHub(url: string) {
    error = "";
    const r = await api("POST", "/api/editor/library", { op: "github", url });
    if (r.status !== 200) return void (error = t("problem", r.data.error || r.status));
    job = { running: true, bytes: 0, error: null, added: null };
    await askJob();
  }
  /** Linking, importing, hiding and removing local sources. */
  async function manage(op: "add-folder" | "add-file" | "remove" | "hide" | "show" | "cancel", pack?: string) {
    error = "";
    confirming = false;
    adding = false;
    // The dialog may stay open while another key is picked: a picture still goes where it was asked for.
    const [where, done] = [at, onpick];
    const r = await api("POST", "/api/editor/library", pack ? { op, pack } : { op });
    if (r.status !== 200) return void (error = t("problem", r.data.error || r.status));
    if (op === "cancel") return askJob();
    if (r.data.icon) return done(r.data.icon, where);
    packs = r.data.packs;
    // A removed source's pictures must not answer for a new one of the same name.
    if (op === "remove") for (const k of Object.keys(pictures)) if (k.startsWith(`${pack}/`)) delete pictures[k];
    if (r.data.added) (chosen = r.data.added), (tab = "library");
    else if (!chosen.startsWith("online:") && !packs.some((p) => p.id === chosen && !p.hidden)) chosen = "all";
  }
  /** Download, cancel and delete, from both tabs. */
  async function act(what: "download" | "cancel" | "delete", set: string) {
    error = "";
    const r = await api("POST", `/api/editor/online-${what}`, { set });
    if (r.status !== 200) error = t("problem", r.data.error || r.status);
    if (what === "delete") {
      confirming = false;
      names = { ...names, [set]: [] };
      asked.delete(set);
    }
    await refresh();
  }
</script>

<div class="picker" role="dialog" aria-label={t("icon")}>
  <div class="row">
    <button type="button" id="add" aria-expanded={adding} onclick={() => (adding = !adding)}>{t("add")} ▾</button>
    <button type="button" class="secondary" id="picker-close" onclick={onclose}>{t("close")}</button>
  </div>
  {#if adding}
    <div class="menu">
      <button type="button" class="secondary" id="add-file" onclick={() => manage("add-file")}>{t("addFile")}</button>
      <button type="button" class="secondary" id="add-folder" onclick={() => manage("add-folder")}>{t("addFolder")}</button>
    </div>
  {/if}
  <div class="tabs2" role="tablist">
    <button type="button" role="tab" class="secondary" id="tab-library" aria-selected={tab === "library"} onclick={() => (tab = "library")}>{t("library")}</button>
    <button type="button" role="tab" class="secondary" id="tab-download" aria-selected={tab === "download"} onclick={() => (tab = "download")}>{t("download")}</button>
  </div>
  {#if error}<p class="st bad" role="alert">{error}</p>{/if}
  {#if tab === "download"}
    <Downloads {sets} {act} />
    <Import {job} onrepo={fromGitHub} oncancel={() => manage("cancel")} />
  {:else}
    <div class="field"><label for="pack">{t("source")}</label>
      <select id="pack" bind:value={chosen} onchange={pickSource}>
        <option value="all">{t("allSources")}</option>
        {#each shown as p (p.id)}<option value={p.id}>{p.name}{p.kind === "own" ? "" : ` · ${t("kind_" + p.kind)}`}</option>{/each}
        {#each sets as s (s.id)}<option value="online:{s.id}">{s.name} ({s.licence}) · {t(s.installed ? "loaded" : "onlineMark")}</option>{/each}
      </select></div>
    {#if mine}
      <div class="row">
        {#if mine.kind === "ulanzi"}
          <button type="button" class="secondary" id="pack-hide" onclick={() => manage("hide", mine.id)}>{t("hidePack")}</button>
        {:else if confirming}
          <span class="hint">{t(mine.kind === "folder" ? "reallyUnlink" : "reallyDelete")}</span>
          <button type="button" class="danger" id="pack-delete-yes" onclick={() => manage("remove", mine.id)}>{t(mine.kind === "folder" ? "remove" : "delete")}</button>
          <button type="button" class="secondary" onclick={() => (confirming = false)}>{t("importNo")}</button>
        {:else}
          <button type="button" class="secondary" id="pack-delete" onclick={() => (confirming = true)}>{t(mine.kind === "folder" ? "unlinkFolder" : "deleteSet")}</button>
        {/if}
      </div>
    {/if}
    {#if selected?.installed}
      <div class="row">
        {#if confirming}
          <span class="hint">{t("reallyDelete")}</span>
          <button type="button" class="danger" id="pack-delete-yes" onclick={() => act("delete", selected.id)}>{t("delete")}</button>
          <button type="button" class="secondary" onclick={() => (confirming = false)}>{t("importNo")}</button>
        {:else}
          <button type="button" class="secondary" id="pack-delete" onclick={() => (confirming = true)}>{t("deleteSet")}</button>
        {/if}
      </div>
    {/if}
    <div class="field"><label for="icon-search">{t("search")}</label><input type="text" id="icon-search" bind:value={search} /></div>
    {#if online.length}
      <div class="colours">
        <label>{t("symbolColour")}<input type="color" id="icon-fg" value={fg} onchange={(e) => (fg = e.currentTarget.value)} /></label>
        <label class="check"><input type="checkbox" id="icon-bg-on" bind:checked={bgOn} /> {t("background")}</label>
        <input type="color" id="icon-bg" aria-label={t("background")} disabled={!bgOn} value={bg} onchange={(e) => (bg = e.currentTarget.value)} />
      </div>
    {/if}
    {#if reason}<p class="st bad offline" role="alert">{t("unreachable", reason)}</p>{/if}
    <div class="icons">
      {#each local as i (`${i.pack}/${i.id}`)}
        <button type="button" class="secondary" data-pack-icon={i.id} draggable="true" ondragend={endDrag} ondragstart={(e) => startDrag(e, { online: false, body: { pack: i.pack, id: i.id } })} title={i.name} aria-label={i.name} onclick={() => add("/api/editor/icon", { pack: i.pack, id: i.id })}>
          {#if pictures[`${i.pack}/${i.id}`]}<img src={pictures[`${i.pack}/${i.id}`]} alt="" draggable="false" />{:else}{i.name}{/if}
        </button>
      {/each}
      {#each online as i (`${i.set}/${i.id}`)}
        <button type="button" class="secondary" data-online-icon="{i.set}/{i.id}" draggable="true" ondragend={endDrag} ondragstart={(e) => startDrag(e, { online: true, body: { set: i.set, id: i.id, fg, bg: back } })} title="{i.id} ({i.set})" aria-label="{i.id} ({i.set})" onclick={() => add("/api/editor/online-icon", { set: i.set, id: i.id, fg, bg: back })}>
          {#if pictures[key(i.set, i.id)]}<img src={pictures[key(i.set, i.id)]} alt="" draggable="false" />{:else}{i.id}{/if}
        </button>
      {/each}
    </div>
    {#if !local.length && !online.length}<p class="hint">{t(chosen === "all" && search.trim().length < 2 ? "typeToSearch" : "nothingFound")}</p>{/if}
    {#if local.length || online.length}<p class="hint">{t("dragHint")}</p>{/if}
    {#each packs.filter((p) => p.hidden) as p (p.id)}
      <div class="row" data-hidden={p.id}><span class="hint">{t("hiddenPack", p.name)}</span>
        <button type="button" class="secondary" onclick={() => manage("show", p.id)}>{t("showPack")}</button></div>
    {/each}
  {/if}
</div>
