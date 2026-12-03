<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { api } from "../lib/api.svelte";
  import { t } from "../lib/i18n";

  let { at, onpick, onclose }: { at: string; onpick: (ref: string, at: string) => void; onclose: () => void } = $props();
  type Pack = { id: string; name: string; icons: { id: string; name: string }[] };
  let packs = $state.raw<Pack[]>([]);
  let chosen = $state("");
  let search = $state("");
  let pictures = $state<Record<string, string>>({});
  let error = $state("");

  const pack = $derived(packs.find((p) => p.id === chosen));
  // Not hundreds of pictures at once: the search narrows them down.
  const found = $derived((pack?.icons ?? []).filter((i) => i.name.toLowerCase().includes(search.toLowerCase())).slice(0, 120));

  onMount(() => {
    api("GET", "/api/editor/packs").then((r) => {
      packs = Array.isArray(r.data) ? r.data : [];
      chosen = packs[0]?.id ?? "";
    }).catch(() => {});
  });
  // A few at a time: the service answers one request after the other, saves must get through.
  async function fetchPictures(from: string, ids: string[], stale: () => boolean) {
    for (let i = 0; i < ids.length && !stale(); i += 24) {
      const r = await api("POST", "/api/editor/icon-data", { pack: from, ids: ids.slice(i, i + 24) });
      for (const [id, url] of Object.entries(r.data)) pictures[`${from}/${id}`] = url as string;
    }
  }
  $effect(() => {
    const from = chosen;
    const wanted = found.map((i) => i.id);
    let over = false;
    const ids = untrack(() => wanted.filter((i) => !(`${from}/${i}` in pictures)));
    if (from && ids.length) fetchPictures(from, ids, () => over).catch(() => {});
    return () => (over = true);
  });

  async function add(body: object, [where, done]: readonly [string, (ref: string, at: string) => void] = [at, onpick]) {
    error = "";
    const r = await api("POST", "/api/editor/icon", body);
    if (r.status === 200) done(r.data.icon, where);
    else error = t("problem", r.data.error || r.status);
  }
  async function ownFile() {
    const asked = [at, onpick] as const;
    const r = await api("POST", "/api/editor/pick", { kind: "image" });
    if (r.data.path) await add({ file: r.data.path }, asked);
  }
</script>

<div class="picker" role="dialog" aria-label={t("icon")}>
  <div class="row">
    <button type="button" id="own-file" onclick={ownFile}>{t("ownFile")}</button>
    <button type="button" class="secondary" id="picker-close" onclick={onclose}>{t("close")}</button>
  </div>
  {#if error}<p class="st bad" role="alert">{error}</p>{/if}
  {#if packs.length}
    <div class="field"><label for="pack">{t("packs")}</label>
      <select id="pack" bind:value={chosen}>{#each packs as p}<option value={p.id}>{p.name}</option>{/each}</select></div>
    <div class="field"><label for="icon-search">{t("search")}</label><input type="text" id="icon-search" bind:value={search} /></div>
    <div class="icons">
      {#each found as i (i.id)}
        <button type="button" class="secondary icon" data-pack-icon={i.id} title={i.name} aria-label={i.name} onclick={() => add({ pack: chosen, id: i.id })}>
          {#if pictures[`${chosen}/${i.id}`]}<img src={pictures[`${chosen}/${i.id}`]} alt="" />{:else}{i.name}{/if}
        </button>
      {/each}
    </div>
  {:else}
    <p class="hint">{t("noPacks")}</p>
  {/if}
</div>
