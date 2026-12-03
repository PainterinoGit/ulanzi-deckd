<script lang="ts">
  // Settings of the deck itself; they are part of the profile and saved with it.
  import type { Clock } from "../lib/doc";
  import { t } from "../lib/i18n";
  import type { Store } from "../lib/store.svelte";
  import Step from "./Step.svelte";

  let { store }: { store: Store } = $props();
  const doc = $derived(store.doc!);
  const brightness = $derived(doc.brightness ?? 80);
  const clock = $derived<Clock>({ view: "clock", hours12: false, ...doc.clock });
  const set = (change: object) => store.change({ ...doc, ...change });
</script>

<Step id="s-device" n="☼" extra>
  <h2>{t("device")}</h2>
  <div class="field"><label for="brightness">{t("brightness", brightness)}</label>
    <input type="range" id="brightness" min="0" max="100" step="5" value={brightness} onchange={(e) => set({ brightness: Number(e.currentTarget.value) })} /></div>
  <div class="field"><label for="clock-view">{t("clockView")}</label>
    <select id="clock-view" value={clock.view} onchange={(e) => set({ clock: { ...clock, view: e.currentTarget.value } })}>
      <option value="clock">{t("viewClock")}</option>
      <option value="stats">{t("viewStats")}</option>
      <option value="background">{t("viewBackground")}</option>
    </select></div>
  <label class="switch"><input type="checkbox" id="hours12" role="switch" checked={clock.hours12} onchange={(e) => set({ clock: { ...clock, hours12: e.currentTarget.checked } })} /> <span>{t("hours12")}</span></label>
  <p class="hint">{t("deviceHint")}</p>
</Step>
