<script lang="ts">
  // The settings of the wide display, shown when it is picked in the grid.
  import { onMount } from "svelte";
  import { api } from "../lib/api.svelte";
  import { clockChoices, type Clock, type WidgetItem } from "../lib/doc";
  import { t } from "../lib/i18n";
  import type { Store } from "../lib/store.svelte";
  import Picture from "./Picture.svelte";

  let { store }: { store: Store } = $props();
  const view = $derived(store.doc?.clock?.view ?? "clock");
  // Until the profile names a folder, deckd.toml's choice counts.
  let fallback = $state("");
  onMount(() => void api("GET", "/api/status").then((r) => (fallback = r.data.config?.clock_folder ?? "")).catch(() => {}));
  const folder = $derived(store.doc?.clock_folder || fallback);
  const WIDGETS = ["calendar", "words", "moon", "gradient", "wave", "aurora", "countdown", "world", "system"];
  const kind = (x: string | WidgetItem) => (typeof x === "string" ? x : x.kind);
  const items = $derived((store.doc?.widgets ?? []).map((x): WidgetItem => (typeof x === "string" ? { kind: x } : x)));
  const has = (w: string) => items.some((x) => x.kind === w);
  // A kind without options is saved as its bare name, as older deckd versions wrote it.
  const save = (list: WidgetItem[]) => store.change({ ...store.doc!, widgets: list.map((x) => (x.target || x.zones?.length ? x : x.kind)) });
  const toggle = (w: string) => save(has(w) ? items.filter((x) => x.kind !== w) : [...items, { kind: w }]);
  const edit = (w: string, patch: Partial<WidgetItem>) => save(items.map((x) => (x.kind === w ? { ...x, ...patch } : x)));
  const item = (w: string) => items.find((x) => x.kind === w);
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
      <label><input type="checkbox" checked={has(w)} onchange={() => toggle(w)} /> {t("widget_" + w)}</label>
    {/each}
  </div>
  {#if has("countdown")}
    <div class="field"><label for="w-target">{t("countdownTarget")}</label>
      <input id="w-target" placeholder="2026-12-24 18:00" value={item("countdown")?.target ?? ""} onchange={(e) => edit("countdown", { target: e.currentTarget.value.trim() })} /></div>
  {/if}
  {#if has("world")}
    <div class="field"><label for="w-zones">{t("worldZones")}</label>
      <textarea id="w-zones" rows="3" placeholder={"Tokyo +9\nNew York -5"} value={(item("world")?.zones ?? []).join("\n")} onchange={(e) => edit("world", { zones: e.currentTarget.value.split("\n").map((z) => z.trim()).filter(Boolean) })}></textarea></div>
  {/if}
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
