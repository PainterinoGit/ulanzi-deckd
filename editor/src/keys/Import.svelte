<script lang="ts">
  import { t } from "../lib/i18n";
  import type { Job } from "./online";

  let { job, onfile, onrepo, oncancel }: { job: Job; onfile: () => void; onrepo: (url: string) => void; oncancel: () => void } = $props();
  let url = $state("");
</script>

<section class="more">
  <h3>{t("morePacks")}</h3>
  <div class="row"><button type="button" class="secondary" id="pack-import" onclick={onfile}>{t("importFile")}</button></div>
  <p class="hint">{t("importFileHint")}</p>
  <div class="repo">
    <div class="field"><label for="repo-url">{t("repoLabel")}</label><input type="text" id="repo-url" placeholder="https://github.com/…" bind:value={url} /></div>
    {#if job.running}
      <progress aria-label={t("repoLabel")}></progress>
      <div class="row"><span class="hint" role="status">{t("repoLoading", (job.bytes / 1048576).toFixed(1))}</span>
        <button type="button" class="secondary stop" onclick={oncancel}>{t("importNo")}</button></div>
    {:else}
      <div class="row"><button type="button" class="secondary" id="repo-go" disabled={!url.trim()} onclick={() => onrepo(url.trim())}>{t("repoGo")}</button></div>
      {#if job.error}<p class="st bad" role="alert">{t("downloadFailed", job.error)}</p>{/if}
      {#if job.added}<p class="hint" role="status">{t("imported")}</p>{/if}
    {/if}
  </div>
  <p class="hint">{t("stores")} <a href="https://marketplace.elgato.com/stream-deck/icons" target="_blank" rel="noreferrer">Elgato Marketplace</a> · <a href="https://ugc.ulanzistudio.com/" target="_blank" rel="noreferrer">Ulanzi</a>. {t("licenceHint")}</p>
</section>
