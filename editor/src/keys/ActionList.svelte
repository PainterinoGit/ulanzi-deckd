<script lang="ts">
  import type { Action } from "../lib/doc";
  import { groupName, t } from "../lib/i18n";

  let { catalog, onadd }: { catalog: Action[]; onadd: (a: Action) => void } = $props();
  let search = $state("");
  const found = $derived(catalog.filter((a) => `${a.name} ${groupName(a.group)}`.toLowerCase().includes(search.trim().toLowerCase())));
  const groups = $derived([...new Set(found.map((a) => a.group))]);
</script>

<section class="actions panel" aria-label={t("addAction")}>
  <h2>{t("addAction")}</h2>
  <p class="hint">{t("actionsHint")}</p>
  <input type="text" id="action-search" placeholder={t("findAction")} aria-label={t("findAction")} bind:value={search} />
  {#each groups as g (g)}
    <h3>{groupName(g)}</h3>
    <ul>
      {#each found.filter((a) => a.group === g) as a (a.id)}
        <li><button type="button" class="item" data-action={a.id} draggable="true" ondragstart={(e) => e.dataTransfer?.setData("text/plain", `action:${a.id}`)} onclick={() => onadd(a)}>{a.name}</button></li>
      {/each}
    </ul>
  {:else}
    <p class="hint">{t("noAction")}</p>
  {/each}
</section>
