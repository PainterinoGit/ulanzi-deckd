<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { api } from "../lib/api.svelte";
  import { t } from "../lib/i18n";
  import Downloads from "./Downloads.svelte";
  import type { OnlineSet } from "./online";

  let { at, onpick, onclose }: { at: string; onpick: (ref: string, at: string) => void; onclose: () => void } = $props();
  type Pack = { id: string; name: string; icons: { id: string; name: string }[] };
  let packs = $state.raw<Pack[]>([]);
  let sets = $state.raw<OnlineSet[]>([]);
  let tab = $state<"library" | "download">("library");
  let chosen = $state("all");
  let search = $state("");
  let pictures = $state<Record<string, string>>({});
  let error = $state("");
  let confirming = $state(false);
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
  const local = $derived(packs.filter((p) => chosen === "all" || chosen === p.id)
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
      if (packs[0] && chosen === "all") chosen = packs[0].id;
    }).catch(() => {});
    refresh().catch(() => {});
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
  async function ownFile() {
    const asked = [at, onpick] as const;
    const r = await api("POST", "/api/editor/pick", { kind: "image" });
    if (r.data.path) await add("/api/editor/icon", { file: r.data.path }, asked);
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
    <button type="button" id="own-file" onclick={ownFile}>{t("ownFile")}</button>
    <button type="button" class="secondary" id="picker-close" onclick={onclose}>{t("close")}</button>
  </div>
  <div class="tabs2" role="tablist">
    <button type="button" role="tab" class="secondary" id="tab-library" aria-selected={tab === "library"} onclick={() => (tab = "library")}>{t("library")}</button>
    <button type="button" role="tab" class="secondary" id="tab-download" aria-selected={tab === "download"} onclick={() => (tab = "download")}>{t("download")}</button>
  </div>
  {#if error}<p class="st bad" role="alert">{error}</p>{/if}
  {#if tab === "download"}
    <Downloads {sets} {act} />
  {:else}
    <div class="field"><label for="pack">{t("source")}</label>
      <select id="pack" bind:value={chosen} onchange={pickSource}>
        <option value="all">{t("allSources")}</option>
        {#each packs as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
        {#each sets as s (s.id)}<option value="online:{s.id}">{s.name} ({s.licence}) · {t(s.installed ? "loaded" : "onlineMark")}</option>{/each}
      </select></div>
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
        <button type="button" class="secondary" data-pack-icon={i.id} title={i.name} aria-label={i.name} onclick={() => add("/api/editor/icon", { pack: i.pack, id: i.id })}>
          {#if pictures[`${i.pack}/${i.id}`]}<img src={pictures[`${i.pack}/${i.id}`]} alt="" />{:else}{i.name}{/if}
        </button>
      {/each}
      {#each online as i (`${i.set}/${i.id}`)}
        <button type="button" class="secondary" data-online-icon="{i.set}/{i.id}" title="{i.id} ({i.set})" aria-label="{i.id} ({i.set})" onclick={() => add("/api/editor/online-icon", { set: i.set, id: i.id, fg, bg: back })}>
          {#if pictures[key(i.set, i.id)]}<img src={pictures[key(i.set, i.id)]} alt="" />{:else}{i.id}{/if}
        </button>
      {/each}
    </div>
    {#if !local.length && !online.length}<p class="hint">{t(chosen === "all" && search.trim().length < 2 ? "typeToSearch" : "nothingFound")}</p>{/if}
  {/if}
</div>
