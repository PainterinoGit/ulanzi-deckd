<script lang="ts">
  // The popup for a new version: install now, or later (not asked again for this version).
  import { t } from "../lib/i18n";
  import { install, lookJob, offered, postpone, up } from "../lib/update.svelte";

  // `unsaved`: installing restarts deckd, which would lose changes in the keys view.
  let { unsaved }: { unsaved: boolean } = $props();
  $effect(() => {
    if (!up.job?.running) return;
    const timer = setTimeout(() => lookJob().catch(() => (up.job = up.job && { ...up.job })), 500);
    return () => clearTimeout(timer);
  });
</script>

{#if offered() || up.job || up.restarting}
  <div class="veil">
    <div class="dialog" id="update-ask" role="alertdialog" aria-labelledby="update-ask-text">
      <p id="update-ask-text">{t("updateFound", up.latest ?? "")}</p>
      {#if up.job}<progress id="ask-bar" max={up.job.total || undefined} value={up.job.total ? up.job.done : undefined} aria-label={t("update")}></progress>{/if}
      {#if up.st.text}<p class="hint" class:bad={up.st.bad} id="ask-st" role="status">{up.st.text}</p>{/if}
      {#if unsaved}<p class="hint">{t("updateUnsaved")}</p>{/if}
      <div class="row">
        <button type="button" id="ask-install" disabled={up.busy || !!up.job || up.restarting || unsaved} onclick={install}>{t("updateNow")}</button>
        <button type="button" class="secondary" id="ask-later" disabled={!!up.job || up.restarting} onclick={postpone}>{t("updateLater")}</button>
      </div>
    </div>
  </div>
{/if}
