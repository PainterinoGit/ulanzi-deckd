<script lang="ts">
  // The list of widgets with the options of each kind; used by the wide display and by widget keys.
  import type { WidgetItem } from "../lib/doc";
  import { t } from "../lib/i18n";

  let { value, onchange }: { value: (string | WidgetItem)[]; onchange: (list: (string | WidgetItem)[]) => void } = $props();
  // The library: kinds by group, so it stays easy to scan as it grows.
  const GROUPS: [string, string[]][] = [
    ["time", ["calendar", "words", "moon", "world", "countdown"]],
    ["tools", ["timer", "stopwatch", "counter"]],
    ["system", ["system", "top", "temps", "battery", "volume", "latency"]],
    ["media", ["playing"]],
  ];
  let search = $state("");
  const shown = $derived(GROUPS.map(([g, ws]): [string, string[]] => [g, ws.filter((w) => t("widget_" + w).toLowerCase().includes(search.trim().toLowerCase()))]).filter(([, ws]) => ws.length));
  const items = $derived((value ?? []).map((x): WidgetItem => (typeof x === "string" ? { kind: x } : x)));
  const has = (w: string) => items.some((x) => x.kind === w);
  // A kind without options is saved as its bare name, as older deckd versions wrote it.
  const save = (list: WidgetItem[]) => onchange(list.map((x) => (x.target || x.zones?.length || x.minutes ? x : x.kind)));
  const toggle = (w: string) => save(has(w) ? items.filter((x) => x.kind !== w) : [...items, { kind: w }]);
  const edit = (w: string, patch: Partial<WidgetItem>) => save(items.map((x) => (x.kind === w ? { ...x, ...patch } : x)));
  const item = (w: string) => items.find((x) => x.kind === w);
  // Offsets from UTC in winter time: deckd has no daylight saving table, so summer shows one hour less.
  const CITIES: [string, number][] = [["Honolulu", -10], ["Anchorage", -9], ["Los Angeles", -8], ["Denver", -7], ["Chicago", -6], ["New York", -5], ["São Paulo", -3], ["Reykjavik", 0], ["London", 0], ["Berlin", 1], ["Paris", 1], ["Rom", 1], ["Athen", 2], ["Kairo", 2], ["Istanbul", 3], ["Moskau", 3], ["Dubai", 4], ["Delhi", 5.5], ["Bangkok", 7], ["Singapur", 8], ["Peking", 8], ["Tokio", 9], ["Seoul", 9], ["Sydney", 10], ["Auckland", 12]];
  const zones = $derived(item("world")?.zones ?? []);
  const addZone = (c: string) => c && zones.length < 3 && edit("world", { zones: [...zones, c] });
  const left = $derived(CITIES.filter(([n, o]) => !zones.includes(`${n} ${o}`)));
</script>

<div class="field library">
  <input type="search" placeholder={t("widgetSearch")} bind:value={search} aria-label={t("widgetSearch")} />
  <div class="scroll">
    {#each shown as [g, ws]}
      <h4>{t("widgetGroup_" + g)}</h4>
      <div class="cards">
        {#each ws as w}
          <button type="button" class="card" class:on={has(w)} aria-pressed={has(w)} onclick={() => toggle(w)}>
            <span class="mark">{has(w) ? "✓" : "+"}</span> {t("widget_" + w)}
          </button>
        {/each}
      </div>
    {:else}
      <p class="none">{t("widgetNone")}</p>
    {/each}
  </div>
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

<style>
  .scroll { max-height: 240px; overflow-y: auto; padding-right: 4px; }
  h4 { margin: 8px 0 4px; font-size: 0.8em; opacity: 0.7; text-transform: uppercase; letter-spacing: 0.05em; }
  .cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); gap: 6px; }
  .card { display: flex; gap: 6px; align-items: center; text-align: left; padding: 8px 10px; border: 1px solid currentColor; border-color: color-mix(in srgb, currentColor 25%, transparent); border-radius: 8px; background: transparent; color: inherit; cursor: pointer; }
  .card:hover { border-color: color-mix(in srgb, currentColor 55%, transparent); }
  .card.on { border-color: #38bdf8; background: color-mix(in srgb, #38bdf8 15%, transparent); }
  .mark { width: 1em; text-align: center; opacity: 0.8; }
  .none { opacity: 0.6; }
</style>
