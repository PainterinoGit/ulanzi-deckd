<script lang="ts">
  // The list of widgets with the options of each kind; used by the wide display and by widget keys.
  import type { WidgetItem } from "../lib/doc";
  import { t } from "../lib/i18n";
  import { api } from "../lib/api.svelte";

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
  const save = (list: WidgetItem[]) => onchange(list.map((x) => (x.target || x.zones?.length || x.minutes || x.device ? x : x.kind)));
  const toggle = (w: string) => save(has(w) ? items.filter((x) => x.kind !== w) : [...items, { kind: w }]);
  const edit = (w: string, patch: Partial<WidgetItem>) => save(items.map((x) => (x.kind === w ? { ...x, ...patch } : x)));
  const item = (w: string) => items.find((x) => x.kind === w);
  // Offsets from UTC in winter time: deckd has no daylight saving table, so summer shows one hour less.
  const CITIES: [string, number][] = [["Honolulu", -10], ["Anchorage", -9], ["Los Angeles", -8], ["Denver", -7], ["Chicago", -6], ["New York", -5], ["São Paulo", -3], ["Reykjavik", 0], ["London", 0], ["Berlin", 1], ["Paris", 1], ["Rom", 1], ["Athen", 2], ["Kairo", 2], ["Istanbul", 3], ["Moskau", 3], ["Dubai", 4], ["Delhi", 5.5], ["Bangkok", 7], ["Singapur", 8], ["Peking", 8], ["Tokio", 9], ["Seoul", 9], ["Sydney", 10], ["Auckland", 12]];
  const zones = $derived(item("world")?.zones ?? []);
  const addZone = (c: string) => c && zones.length < 3 && edit("world", { zones: [...zones, c] });
  // Devices Windows knows a battery level of (Bluetooth mouse, headset, controller); loaded when the battery widget is on.
  let devices: { value: string; label: string }[] = $state([]);
  let asked = false;
  $effect(() => {
    if (has("battery") && !asked) {
      asked = true;
      api("GET", "/api/editor/list/batteries").then((r) => (devices = r.data?.items ?? [])).catch(() => {});
    }
  });
  const left = $derived(CITIES.filter(([n, o]) => !zones.includes(`${n} ${o}`)));
</script>

<div class="field library">
  <input type="search" placeholder={t("widgetSearch")} bind:value={search} aria-label={t("widgetSearch")} />
  <div class="scroll">
    {#each shown as [g, ws]}
      <h4>{t("widgetGroup_" + g)}</h4>
      <div class="cards">
        {#each ws as w}
          <button type="button" class="tile" class:on={has(w)} aria-pressed={has(w)} onclick={() => toggle(w)}>
            <span class="mark" aria-hidden="true">{has(w) ? "✓" : "+"}</span><span class="name">{t("widget_" + w)}</span>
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
{#if has("battery")}
  <div class="field"><label for="w-device">{t("batteryOf")}</label>
    <select id="w-device" value={item("battery")?.device ?? ""} onchange={(e) => edit("battery", { device: e.currentTarget.value })}>
      <option value="">{t("batteryPc")}</option>
      {#each devices as d}<option value={d.value}>{d.label}</option>{/each}
      {#if item("battery")?.device && !devices.some((d) => d.value === item("battery")?.device)}<option value={item("battery")?.device}>{item("battery")?.device}</option>{/if}
    </select>
    {#if !devices.length}<small>{t("batteryNone")}</small>{/if}</div>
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
  .library { display: grid; gap: var(--s2); }
  .library input[type=search] { width: 100%; min-height: 40px; padding: 0 12px; border-radius: 8px; border: 1px solid var(--line-strong); background: var(--bg); color: var(--text); font: inherit; }
  .library input[type=search]::placeholder { color: var(--text-dim); }
  .library input[type=search]:hover { border-color: var(--text-dim); }
  .scroll { max-height: 280px; overflow-y: auto; padding: 0 var(--s1) var(--s1) 0; scrollbar-width: thin; }
  h4 { margin: var(--s3) 0 var(--s2); font-size: 12px; font-weight: 600; color: var(--text-dim); text-transform: uppercase; letter-spacing: 0.06em; }
  h4:first-child { margin-top: 0; }
  .cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(130px, 1fr)); gap: var(--s2); }
  .tile { display: flex; gap: var(--s2); align-items: center; justify-content: flex-start; min-height: 44px; padding: 0 var(--s3); text-align: left; font-size: 14px; line-height: 1.2;
          border: 1px solid var(--line-strong); border-radius: 8px; background: var(--muted); color: var(--text); cursor: pointer; transition: border-color .15s ease-out, background-color .15s ease-out; }
  .tile:hover { border-color: var(--text-dim); }
  .tile.on { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 16%, var(--muted)); }
  .mark { flex: none; width: 18px; height: 18px; display: grid; place-items: center; border-radius: 50%; font-size: 12px; font-weight: 700; color: var(--text-dim); border: 1px solid var(--line-strong); }
  .tile.on .mark { background: var(--accent); border-color: var(--accent); color: var(--on-accent); }
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .none { margin: 0; color: var(--text-dim); }
</style>
