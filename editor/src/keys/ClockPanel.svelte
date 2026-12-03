<script lang="ts">
  // The settings of the wide display, shown when it is picked in the grid.
  import { onMount } from "svelte";
  import { api } from "../lib/api.svelte";
  import { FOLDER, type Clock } from "../lib/doc";
  import { t } from "../lib/i18n";
  import type { Store } from "../lib/store.svelte";
  import Picture from "./Picture.svelte";

  let { store }: { store: Store } = $props();
  const view = $derived(store.doc?.clock?.view ?? "clock");
  // Until the profile names a folder, deckd.toml's choice counts.
  let fallback = $state("");
  onMount(() => void api("GET", "/api/status").then((r) => (fallback = r.data.config?.clock_folder ?? "")).catch(() => {}));
  const folder = $derived(store.doc?.clock_folder || fallback);
  const folders = $derived([...new Set([folder, ...Object.values(store.doc?.pages ?? {}).flatMap((p) => Object.values(p.keys).filter((k) => k.action === FOLDER).map((k) => k.title))])].filter(Boolean).sort());
</script>

<h2>{t("clock")}</h2>
<div class="field"><label for="clock-view">{t("clockView")}</label>
  <select id="clock-view" value={view} onchange={(e) => store.change({ ...store.doc!, clock: { view: e.currentTarget.value as Clock["view"] } })}>
    <option value="clock">{t("viewClock")}</option>
    <option value="date">{t("viewDate")}</option>
    <option value="stats">{t("viewStats")}</option>
    <option value="background">{t("viewBackground")}</option>
  </select></div>
<div class="field"><label for="clock-folder">{t("clockLabel")}</label>
  <select id="clock-folder" value={folder} onchange={(e) => store.change({ ...store.doc!, clock_folder: e.currentTarget.value })}>
    {#each folders as f}<option value={f}>{f}</option>{/each}
  </select></div>
<Picture {store} kind="background" />
<p class="hint">{t("deviceHint")}</p>
