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
  const WIDGETS = ["calendar", "words", "moon", "countdown", "world", "system", "timer", "stopwatch", "counter"];
  const kind = (x: string | WidgetItem) => (typeof x === "string" ? x : x.kind);
  const items = $derived((store.doc?.widgets ?? []).map((x): WidgetItem => (typeof x === "string" ? { kind: x } : x)));
  const has = (w: string) => items.some((x) => x.kind === w);
  // A kind without options is saved as its bare name, as older deckd versions wrote it.
  const save = (list: WidgetItem[]) => store.change({ ...store.doc!, widgets: list.map((x) => (x.target || x.zones?.length || x.minutes ? x : x.kind)) });
  const toggle = (w: string) => save(has(w) ? items.filter((x) => x.kind !== w) : [...items, { kind: w }]);
  const edit = (w: string, patch: Partial<WidgetItem>) => save(items.map((x) => (x.kind === w ? { ...x, ...patch } : x)));
  const item = (w: string) => items.find((x) => x.kind === w);
  // Offsets from UTC in winter time: deckd has no daylight saving table, so summer shows one hour less.
  const CITIES: [string, number][] = [["Honolulu", -10], ["Anchorage", -9], ["Los Angeles", -8], ["Denver", -7], ["Chicago", -6], ["New York", -5], ["São Paulo", -3], ["Reykjavik", 0], ["London", 0], ["Berlin", 1], ["Paris", 1], ["Rom", 1], ["Athen", 2], ["Kairo", 2], ["Istanbul", 3], ["Moskau", 3], ["Dubai", 4], ["Delhi", 5.5], ["Bangkok", 7], ["Singapur", 8], ["Peking", 8], ["Tokio", 9], ["Seoul", 9], ["Sydney", 10], ["Auckland", 12]];
  const zones = $derived(item("world")?.zones ?? []);
  const addZone = (c: string) => c && zones.length < 3 && edit("world", { zones: [...zones, c] });
  const left = $derived(CITIES.filter(([n, o]) => !zones.includes(`${n} ${o}`)));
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
      <input id="w-target" type="datetime-local" value={(item("countdown")?.target ?? "").replace(" ", "T")} onchange={(e) => edit("countdown", { target: e.currentTarget.value.replace("T", " ") })} /></div>
  {/if}
  {#if has("timer")}
    <div class="field"><label for="w-minutes">{t("timerMinutes")}</label>
      <input id="w-minutes" type="number" min="1" max="999" placeholder="5" value={item("timer")?.minutes || ""} onchange={(e) => edit("timer", { minutes: Math.max(0, Math.min(999, Math.round(Number(e.currentTarget.value)) || 0)) })} /></div>
  {/if}
  {#if has("world")}
    <div class="field"><label for="w-zone">{t("worldZones")}</label>
      {#each zones as z}
        <div class="row">{z.slice(0, z.lastIndexOf(" "))} <button type="button" onclick={() => edit("world", { zones: zones.filter((x) => x !== z) })} aria-label={t("remove")}>×</button></div>
      {/each}
      {#if zones.length < 3}
        <select id="w-zone" value="" onchange={(e) => { addZone(e.currentTarget.value); e.currentTarget.value = ""; }}>
          <option value="">{t("worldAdd")}</option>
          {#each left as [n, o]}<option value={`${n} ${o}`}>{n}</option>{/each}
        </select>
      {/if}
    </div>
  {/if}
{/if}
<div class="field"><label for="clock-folder">{t("clockLabel")}</label>
  <select id="clock-folder" value={folder} onchange={(e) => store.change({ ...store.doc!, clock_folder: e.currentTarget.value })}>
    {#each folders as f}<option value={f}>{f}</option>{/each}
  </select></div>
<Picture {store} kind="background" />
<p class="hint">{t("deviceHint")}</p>
