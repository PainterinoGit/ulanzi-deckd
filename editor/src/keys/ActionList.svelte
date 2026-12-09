<script lang="ts">
  import type { Action } from "../lib/doc";
  import { groupName, t } from "../lib/i18n";

  let { catalog, onadd }: { catalog: Action[]; onadd: (a: Action) => void } = $props();
  let search = $state("");
  const found = $derived(catalog.filter((a) => a.id !== "com.deckd.widget" && `${a.name} ${a.family ?? ""} ${groupName(a.group)}`.toLowerCase().includes(search.trim().toLowerCase())));
  // The variants of a family share one entry; the settings pick the variant.
  const listed = $derived(found.filter((a, i) => !a.family || found.findIndex((b) => b.family === a.family) === i));
  const groups = $derived([...new Set(listed.map((a) => a.group))]);
</script>

<section class="actions panel" aria-label={t("addAction")}>
  <h2>{t("addAction")}</h2>
  <p class="hint">{t("actionsHint")}</p>
  <input type="text" id="action-search" placeholder={t("findAction")} aria-label={t("findAction")} bind:value={search} />
  <div class="scroll">
  {#each groups as g (g)}
    <h3>{groupName(g)}</h3>
    <ul>
      {#each listed.filter((a) => a.group === g) as a (a.id)}
        <li><button type="button" class="item" data-action={a.id} draggable="true" ondragstart={(e) => e.dataTransfer?.setData("text/plain", `action:${a.id}`)} onclick={() => onadd(a)}>{a.family ?? a.name}</button></li>
      {/each}
    </ul>
  {:else}
    <p class="hint">{t("noAction")}</p>
  {/each}
  </div>
</section>

<style>
  /* The list scrolls on its own; group titles stay at the top while their group passes. */
  .scroll { max-height: calc(100vh - 330px); min-height: 200px; overflow-y: auto; padding-right: var(--s1); scrollbar-width: thin; }
  .scroll :global(h3) { position: sticky; top: 0; z-index: 1; margin: 0; padding: var(--s2) 0 var(--s1); background: var(--card, var(--bg)); border-top: 0; }
  .scroll :global(ul) { grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: var(--s1); padding-bottom: var(--s2); }
  .scroll :global(.item) { min-height: 40px; font-size: 14px; text-align: left; }
</style>
