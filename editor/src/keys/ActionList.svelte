<script lang="ts">
  import type { Action } from "../lib/doc";
  import { lang, t } from "../lib/i18n";

  let { catalog, onadd }: { catalog: Action[]; onadd: (a: Action) => void } = $props();
  const groups = $derived([...new Set(catalog.map((a) => a.group))]);
  const GROUP: Record<string, string> = { pages: "Pages / Seiten", system: "System", sound: "Sound", audio: "Audio", obs: "OBS", discord: "Discord", monitor: "Monitor" };
</script>

<section class="actions">
  <h2>{t("actions")}</h2>
  <p class="hint">{t("actionsHint")}</p>
  {#each groups as g}
    <details>
      <summary>{GROUP[g] ?? g}</summary>
      {#each catalog.filter((a) => a.group === g) as a (a.id)}
        <button type="button" class="page" data-action={a.id} draggable="true" ondragstart={(e) => e.dataTransfer?.setData("text/plain", `action:${a.id}`)} onclick={() => onadd(a)}>{a.name[lang]}</button>
      {/each}
    </details>
  {/each}
</section>
