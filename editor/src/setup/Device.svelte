<script lang="ts">
  // Settings of the deck itself; they are part of the profile and saved with it.
  import { api } from "../lib/api.svelte";
  import type { Clock, Doc } from "../lib/doc";
  import { t } from "../lib/i18n";
  import { icons, want } from "../lib/icons.svelte";
  import type { Store } from "../lib/store.svelte";
  import { cover } from "./resize";
  import Step from "./Step.svelte";

  let { store }: { store: Store } = $props();
  const doc = $derived(store.doc!);
  const brightness = $derived(doc.brightness ?? 80);
  const view = $derived(doc.clock?.view ?? "clock");
  const standby = $derived(doc.standby_minutes ?? 0);
  const minutes = $derived([...new Set([0, 5, 15, 30, 60, standby])].sort((a, b) => a - b));
  const set = (change: Partial<Doc>) => store.change({ ...store.doc!, ...change });
  let error = $state("");

  // The sizes Ulanzi Studio uploads.
  const pictures = [
    { id: "standby", key: "standby_picture", w: 1220, h: 708, type: "image/jpeg", label: "standbyPicture", hint: "standbyPictureHint" },
    { id: "background", key: "clock_background", w: 458, h: 196, type: "image/png", label: "displayPicture", hint: "backgroundHint" },
  ] as const;
  $effect(() => void want(pictures.map((p) => doc[p.key] ?? "")));

  async function choose(p: (typeof pictures)[number], input: HTMLInputElement) {
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    error = "";
    try {
      const r = await api("POST", "/api/editor/screen-picture", { kind: p.id, data: await cover(file, p.w, p.h, p.type) });
      if (r.status === 200) set({ [p.key]: r.data.icon });
      else error = t("problem", r.data.error || r.status);
    } catch (e: any) {
      error = t("problem", e.message || String(e));
    }
  }
</script>

<Step id="s-device" n="☼" extra>
  <h2>{t("device")}</h2>
  <div class="field"><label for="brightness">{t("brightness", brightness)}</label>
    <input type="range" id="brightness" min="0" max="100" step="5" value={brightness} onchange={(e) => set({ brightness: Number(e.currentTarget.value) })} /></div>
  <div class="field"><label for="clock-view">{t("clockView")}</label>
    <select id="clock-view" value={view} onchange={(e) => set({ clock: { view: e.currentTarget.value as Clock["view"] } })}>
      <option value="clock">{t("viewClock")}</option>
      <option value="date">{t("viewDate")}</option>
      <option value="stats">{t("viewStats")}</option>
      <option value="background">{t("viewBackground")}</option>
    </select></div>
  <div class="field"><label for="standby">{t("standby")}</label>
    <select id="standby" value={String(standby)} onchange={(e) => set({ standby_minutes: Number(e.currentTarget.value) })}>
      {#each minutes as m}<option value={String(m)}>{m ? t("minutes", m) : t("never")}</option>{/each}
    </select></div>
  {#each pictures as p}
    <div class="field screen">
      <label for="{p.id}-file">{t(p.label)}</label>
      {#if doc[p.key] && icons[doc[p.key]!]}<img src={icons[doc[p.key]!]} alt="" />{/if}
      <input type="file" id="{p.id}-file" accept="image/png,image/jpeg" onchange={(e) => choose(p, e.currentTarget)} />
      {#if doc[p.key]}<button type="button" class="secondary" id="{p.id}-remove" onclick={() => set({ [p.key]: "" })}>{t("remove")}</button>{/if}
      <p class="hint">{t(p.hint)}</p>
    </div>
  {/each}
  {#if error}<p class="st bad" role="alert">{error}</p>{/if}
  <p class="hint">{t("deviceHint")}</p>
</Step>
