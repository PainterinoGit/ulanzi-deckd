<script lang="ts">
  import { t } from "../lib/i18n";
  import type { OnlineSet } from "./online";

  let { sets, act }: { sets: OnlineSet[]; act: (what: "download" | "cancel" | "delete", set: string) => void } = $props();
  let confirming = $state("");
</script>

<ul class="sets">
  {#each sets as s (s.id)}
    <li data-set={s.id}>
      <strong>{s.name}</strong> <span class="hint">{s.licence}{s.installed ? ` · ${t("loaded")}` : ""}</span>
      {#if s.running}
        <progress aria-label={s.name} max={s.total || 1} value={s.total ? s.done : undefined}></progress>
        <div class="row"><span class="hint" role="status">{s.total ? `${s.done} / ${s.total}` : t("preparing")}</span>
          <button type="button" class="secondary stop" onclick={() => act("cancel", s.id)}>{t("importNo")}</button></div>
      {:else if s.installed}
        <div class="row">
          {#if confirming === s.id}
            <span class="hint">{t("reallyDelete")}</span>
            <button type="button" class="danger yes" onclick={() => { confirming = ""; act("delete", s.id); }}>{t("delete")}</button>
            <button type="button" class="secondary" onclick={() => (confirming = "")}>{t("importNo")}</button>
          {:else}
            <button type="button" class="secondary drop" onclick={() => (confirming = s.id)}>{t("deleteSet")}</button>
          {/if}
        </div>
      {:else}
        {#if s.error}<p class="st bad" role="alert">{t("downloadFailed", s.error)}</p>{/if}
        <div class="row"><button type="button" class="secondary get" disabled={sets.some((o) => o.running)} onclick={() => act("download", s.id)}>{t("downloadGo")}</button></div>
      {/if}
    </li>
  {/each}
</ul>
<p class="hint">{t("downloadHint")}</p>
