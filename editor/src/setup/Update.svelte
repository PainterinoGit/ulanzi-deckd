<script lang="ts">
  import { onMount } from "svelte";
  import { t } from "../lib/i18n";
  import { install, look, lookJob, refresh, run, setCheck, up } from "../lib/update.svelte";
  import Step from "./Step.svelte";

  // `unsaved`: installing restarts deckd, which would lose changes in the keys view.
  let { unsaved }: { unsaved: boolean } = $props();
  $effect(() => {
    if (!up.job?.running) return;
    const timer = setTimeout(() => lookJob().catch(() => (up.job = up.job && { ...up.job })), 500);
    return () => clearTimeout(timer);
  });
  onMount(() => void run(refresh));
</script>

<Step id="s-update" n="↑" extra>
  <h2>{t("update")}</h2>
  <p class="hint">{t("updateCurrent", up.current)}</p>
  <div class="row">
    <button type="button" class="secondary" id="update-check" disabled={up.busy || up.restarting} onclick={look}>{t("updateCheck")}</button>
    {#if up.latest}<button type="button" id="update-install" disabled={up.busy || !!up.job || up.restarting || unsaved} onclick={install}>{t("updateInstall", up.latest)}</button>{/if}
  </div>
  {#if up.job}<progress id="update-bar" max={up.job.total || undefined} value={up.job.total ? up.job.done : undefined} aria-label={t("update")}></progress>{/if}
  {#if up.latest && unsaved}<p class="hint">{t("updateUnsaved")}</p>{/if}
  <p class="st" class:bad={up.st.bad} id="update-st" role="status">{up.st.text}</p>
  <label class="switch"><input type="checkbox" id="update-auto" role="switch" checked={up.check} disabled={up.busy} onchange={(e) => setCheck(e.currentTarget.checked)}> <span>{t("updateAuto")}</span></label>
  <p class="hint">{t("updateAutoHint")}</p>
</Step>
