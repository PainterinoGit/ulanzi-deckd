<script lang="ts" module>
  export type Entry = {
    source: string; id: string; folder: string | null; name: string; author: string; description: string; version: string; size: string;
    category: string; downloads: number; updated: string; long: string; changes: string; link: string; security: string;
    icon: boolean; cover: boolean; shots: number;
  };
</script>

<script lang="ts">
  // The catalogue as tiles, one entry opened large. Everything in it is foreign text.
  import { untrack, type Snippet } from "svelte";
  import { api } from "../lib/api.svelte";
  import { language, t } from "../lib/i18n";

  let { entries, action }: { entries: Entry[]; action: Snippet<[Entry]> } = $props();
  const SHOWN = 60;

  let search = $state(""), source = $state(""), category = $state(""), sort = $state("popular");
  let open = $state.raw<Entry | null>(null);
  let pictures = $state.raw<Record<string, string>>({});

  const categories = $derived.by(() => {
    const count: Record<string, number> = {};
    for (const e of entries) if (e.category) count[e.category] = (count[e.category] ?? 0) + 1;
    return Object.keys(count).filter((c) => count[c] >= 3).sort();
  });
  const order: Record<string, (a: Entry, b: Entry) => number> = {
    popular: (a, b) => b.downloads - a.downloads,
    new: (a, b) => b.updated.localeCompare(a.updated),
    name: () => 0, // the list arrives by name
  };
  const found = $derived(
    entries
      .filter((e) => (!source || e.source === source) && (!category || e.category === category)
        && `${e.name} ${e.author} ${e.description}`.toLowerCase().includes(search.trim().toLowerCase()))
      .sort(order[sort]),
  );
  const pages = $derived(Math.max(1, Math.ceil(found.length / SHOWN)));
  // A new search or order starts at the first page; writable until then.
  let page = $derived.by(() => { void [search, source, category, sort]; return 0; });
  const at = $derived(Math.min(page, pages - 1));
  const shown = $derived(found.slice(at * SHOWN, (at + 1) * SHOWN));
  function turn(by: number) {
    page = at + by;
    document.getElementById("plugin-search")?.scrollIntoView?.();
  }

  const key = (e: Entry, which: string) => `${e.source} ${e.id} ${which}`;
  const shots = (e: Entry) => Array.from({ length: e.shots }, (_, i) => String(i));
  const want = $derived.by(() => {
    const of = (e: Entry, which: string) => ({ source: e.source, id: e.id, which });
    const large = open ? [...(open.cover ? ["cover"] : []), ...shots(open)].map((w) => of(open!, w)) : [];
    return [...large, ...shown.filter((e) => e.icon).map((e) => of(e, "icon"))];
  });
  // Pictures arrive a few at a time: ask until every one wanted has an answer.
  $effect(() => {
    const wanted = want;
    let timer: ReturnType<typeof setTimeout> | undefined, over = false;
    let have = untrack(() => pictures);
    async function ask() {
      const missing = wanted.filter((w) => !(`${w.source} ${w.id} ${w.which}` in have));
      if (!missing.length) return;
      const r = await api("POST", "/api/plugins/pictures", { want: missing }).catch(() => null);
      if (r?.status !== 200) return;
      have = { ...have, ...r.data };
      pictures = { ...untrack(() => pictures), ...r.data };
      if (!over) timer = setTimeout(ask, 400);
    }
    void ask();
    return () => { over = true; clearTimeout(timer); };
  });

  const number = (n: number) => n.toLocaleString(language() === "de" ? "de-DE" : "en-US");
  const facts = (e: Entry) =>
    [
      ["factSource", t("source_" + e.source)], ["factAuthor", e.author], ["factVersion", e.version], ["factUpdated", e.updated],
      ["factDownloads", e.downloads ? number(e.downloads) : ""], ["factSize", e.size], ["factCategory", e.category],
      ["factSecurity", e.security ? t(e.security === "clean" ? "securityClean" : "securityFindings") : ""],
    ].filter(([, value]) => value);
  // Some catalogue pictures are broken files at their source.
  const hide = (e: Event) => ((e.currentTarget as HTMLImageElement).hidden = true);
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape") open = null; }} />

<div class="filters">
  <label class="sr-only" for="plugin-search">{t("pluginSearch")}</label>
  <input type="text" id="plugin-search" placeholder={t("pluginSearch")} bind:value={search} />
  <label class="sr-only" for="plugin-source">{t("factSource")}</label>
  <select id="plugin-source" bind:value={source}>
    <option value="">{t("pluginAllSources")}</option>
    <option value="ulanzi">{t("source_ulanzi")}</option>
    <option value="community">{t("source_community")}</option>
    <option value="openaction">{t("source_openaction")}</option>
    <option value="elgato">{t("source_elgato")}</option>
  </select>
  <label class="sr-only" for="plugin-category">{t("factCategory")}</label>
  <select id="plugin-category" bind:value={category}>
    <option value="">{t("pluginAllCategories")}</option>
    {#each categories as c}<option value={c}>{c}</option>{/each}
  </select>
  <label class="sr-only" for="plugin-sort">{t("pluginSort")}</label>
  <select id="plugin-sort" bind:value={sort}>
    <option value="popular">{t("sortPopular")}</option>
    <option value="new">{t("sortNew")}</option>
    <option value="name">{t("sortName")}</option>
  </select>
</div>

{#snippet icon(e: Entry)}
  <span class="icon">{#if pictures[key(e, "icon")]}<img src={pictures[key(e, "icon")]} alt="" onerror={hide} />{/if}</span>
{/snippet}

<div id="found">
  {#each shown as e (e.source + e.id)}
    <article>
      <div class="head">
        {@render icon(e)}
        <div class="grow">
          <button type="button" class="open" onclick={() => (open = e)}>{e.name}</button>
          <p class="hint">{[e.author, e.downloads ? "↓ " + number(e.downloads) : ""].filter(Boolean).join(" · ")}</p>
        </div>
      </div>
      <p class="hint about">{e.description}</p>
      <div class="foot"><span class="tag">{t("source_" + e.source)}</span>{@render action(e)}</div>
    </article>
  {/each}
</div>
{#if pages > 1}
  <nav class="pager" aria-label={t("pluginPages")}>
    <button type="button" class="secondary" id="page-back" disabled={at === 0} onclick={() => turn(-1)}>{t("pagePrev")}</button>
    <span class="hint">{t("pageOf", at + 1, pages)}</span>
    <button type="button" class="secondary" id="page-next" disabled={at === pages - 1} onclick={() => turn(1)}>{t("pageNext")}</button>
  </nav>
{/if}

{#if open}
  <div class="veil" role="presentation" onclick={(e) => { if (e.target === e.currentTarget) open = null; }}>
    <div class="dialog" id="detail" role="dialog" aria-modal="true" aria-labelledby="detail-name">
      <div class="head">
        {@render icon(open)}
        <h2 class="grow" id="detail-name">{open.name}</h2>
        {@render action(open)}
        <button type="button" class="secondary" id="detail-close" onclick={() => (open = null)}>{t("close")}</button>
      </div>
      {#if pictures[key(open, "cover")]}<img class="cover" src={pictures[key(open, "cover")]} alt="" onerror={hide} />{/if}
      <p class="prose">{open.long || open.description}</p>
      {#if open.shots}
        <div class="shots">
          {#each shots(open) as n}{#if pictures[key(open, n)]}<img src={pictures[key(open, n)]} alt="{open.name} {Number(n) + 1}" onerror={hide} />{/if}{/each}
        </div>
      {/if}
      <dl>{#each facts(open) as [name, value]}<dt>{t(name)}</dt><dd>{value}</dd>{/each}</dl>
      {#if open.changes}<h3>{t("pluginChanges")}</h3><p class="prose">{open.changes}</p>{/if}
      {#if open.link}<p><a href={open.link} target="_blank" rel="noreferrer">{t("pluginPage")}</a></p>{/if}
    </div>
  </div>
{/if}
