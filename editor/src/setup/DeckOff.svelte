<script lang="ts">
  // Quit or shutdown: deck dark instead of its standby picture (`deck.off_with_pc`); off = as before.
  import { onMount } from "svelte";
  import { api } from "../lib/api.svelte";
  import { t } from "../lib/i18n";
  import Step from "./Step.svelte";

  let off = $state<boolean | null>(null);
  let problem = $state(""), busy = $state(false);

  async function set(box: HTMLInputElement) {
    busy = true;
    try {
      const r = await api("POST", "/api/deck", { off: box.checked });
      problem = r.status === 200 ? "" : r.data.error || String(r.status);
      if (r.status === 200) off = r.data.off;
    } catch { /* the banner says the service is gone */ }
    box.checked = !!off;
    busy = false;
  }
  onMount(() => {
    api("GET", "/api/deck").then((r) => { if (r.status === 200) off = r.data.off; }).catch(() => {});
  });
</script>

<Step id="s-deck" n="D" extra>
  <h2>{t("dkOff")}</h2>
  <label class="switch"><input type="checkbox" id="deck-off" role="switch" checked={!!off} disabled={busy || off === null}
    onchange={(e) => set(e.currentTarget)}> <span>{t("dkOffAllow")}</span></label>
  <p class="hint">{t("dkOffWhat")}</p>
  <p class="st" class:bad={!!problem} id="deck-st" role="status">{problem ? t("problem", problem) : ""}</p>
</Step>
