<script lang="ts">
  // Brightness and standby of the deck, under the grid; part of the profile and saved with it.
  import type { Doc } from "../lib/doc";
  import { t } from "../lib/i18n";
  import type { Store } from "../lib/store.svelte";
  import Picture from "./Picture.svelte";

  let { store }: { store: Store } = $props();
  const brightness = $derived(store.doc?.brightness ?? 80);
  const standby = $derived(store.doc?.standby_minutes ?? 0);
  const minutes = $derived([...new Set([0, 5, 15, 30, 60, standby])].sort((a, b) => a - b));
  const set = (change: Partial<Doc>) => store.change({ ...store.doc!, ...change });
</script>

<section class="devicebar">
  <div class="field"><label for="brightness">{t("brightness", brightness)}</label>
    <input type="range" id="brightness" min="0" max="100" step="5" value={brightness} onchange={(e) => set({ brightness: Number(e.currentTarget.value) })} /></div>
  <div class="field"><label for="standby">{t("standby")}</label>
    <select id="standby" value={String(standby)} onchange={(e) => set({ standby_minutes: Number(e.currentTarget.value) })}>
      {#each minutes as m}<option value={String(m)}>{m ? t("minutes", m) : t("never")}</option>{/each}
    </select>
    <p class="hint">{t("standbyHint")}</p></div>
  <Picture {store} kind="standby" />
</section>
