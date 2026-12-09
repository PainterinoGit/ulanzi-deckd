<script lang="ts">
  // The settings of the wide display, shown when it is picked in the grid.
  import { onMount } from "svelte";
  import { api } from "../lib/api.svelte";
  import { clockChoices, type Clock } from "../lib/doc";
  import { t } from "../lib/i18n";
  import type { Store } from "../lib/store.svelte";
  import Picture from "./Picture.svelte";

  let { store }: { store: Store } = $props();
  const view = $derived(store.doc?.clock?.view ?? "clock");
  // Until the profile names a folder, deckd.toml's choice counts.
  let fallback = $state("");
  onMount(() => void api("GET", "/api/status").then((r) => (fallback = r.data.config?.clock_folder ?? "")).catch(() => {}));
  const folder = $derived(store.doc?.clock_folder || fallback);
  const WIDGETS = ["calendar", "words", "moon", "gradient", "wave", "aurora"];
  const widgets = $derived(store.doc?.widgets ?? []);
  const toggle = (w: string) => store.change({ ...store.doc!, widgets: widgets.includes(w) ? widgets.filter((x) => x !== w) : [...widgets, w] });
  const folders = $derived([...new Set([folder, ...(store.doc ? clockChoices(store.doc) : [])])].filter(Boolean).sort());
</script>

<h2>{t("clock")}</h2>
<div class="field"><label for="clock-view">{t("clockView")}</label>
  <select id="clock-view" value={view} onchange={(e) => store.change({ ...store.doc!, clock: { view: e.currentTarget.value as Clock["view"] } })}>
    <option value="clock">{t("viewClock")}</option>
    <option value="date">{t("viewDate")}</option>
    <option value="stats">{t("viewStats")}</option>
    <option value="background">{t("viewBackground")}</option>
    <option value="widgets">{t("viewWidgets")}</option>
  </select></div>
{#if view === "widgets"}
  <div class="field">
    {#each WIDGETS as w}
      <label><input type="checkbox" checked={widgets.includes(w)} onchange={() => toggle(w)} /> {t("widget_" + w)}</label>
    {/each}
  </div>
  <div class="field"><label for="clock-press">{t("pressWhat")}</label>
    <select id="clock-press" value={store.doc?.page_press ? "page" : "widget"} onchange={(e) => store.change({ ...store.doc!, page_press: e.currentTarget.value === "page" })}>
      <option value="widget">{t("pressWidget")}</option>
      <option value="page">{t("pressPage")}</option>
    </select></div>
{/if}
<div class="field"><label for="clock-folder">{t("clockLabel")}</label>
  <select id="clock-folder" value={folder} onchange={(e) => store.change({ ...store.doc!, clock_folder: e.currentTarget.value })}>
    {#each folders as f}<option value={f}>{f}</option>{/each}
  </select></div>
<Picture {store} kind="background" />
<p class="hint">{t("deviceHint")}</p>
