<script lang="ts">
  // The settings of the wide display, shown when it is picked in the grid.
  import type { Clock } from "../lib/doc";
  import { t } from "../lib/i18n";
  import type { Store } from "../lib/store.svelte";
  import Picture from "./Picture.svelte";

  let { store }: { store: Store } = $props();
  const view = $derived(store.doc?.clock?.view ?? "clock");
</script>

<h2>{t("clock")}</h2>
<div class="field"><label for="clock-view">{t("clockView")}</label>
  <select id="clock-view" value={view} onchange={(e) => store.change({ ...store.doc!, clock: { view: e.currentTarget.value as Clock["view"] } })}>
    <option value="clock">{t("viewClock")}</option>
    <option value="date">{t("viewDate")}</option>
    <option value="stats">{t("viewStats")}</option>
    <option value="background">{t("viewBackground")}</option>
  </select></div>
<Picture {store} kind="background" />
<p class="hint">{t("deviceHint")}</p>
