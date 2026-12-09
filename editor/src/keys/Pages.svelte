<script lang="ts">
  import { ui } from "../lib/api.svelte";
  import { addFolder, pageTree, SLOTS } from "../lib/doc";
  import { t } from "../lib/i18n";
  import Icon from "../lib/Icon.svelte";
  import type { Store } from "../lib/store.svelte";

  let { store }: { store: Store } = $props();
  const doc = $derived(store.doc!);
  const tree = $derived(pageTree(doc));
  /** Per row: whether the line of each ancestor level goes on below it, and whether the row is the last of its level. */
  const guides = $derived(
    tree.map((p, i) => {
      const goes = (level: number) => {
        for (const q of tree.slice(i + 1)) {
          if (q.depth < level) return false;
          if (q.depth === level) return true;
        }
        return false;
      };
      return { up: Array.from({ length: Math.max(0, p.depth - 1) }, (_, n) => goes(n + 1)), last: !goes(p.depth) };
    }),
  );
  const free = $derived(SLOTS.find((s) => !doc.pages[store.page]?.keys[s]));
  function add() {
    if (!free) return;
    const made = addFolder(doc, store.page, free, t("newPage"), t("backKey"));
    store.change(made.doc);
    store.open(made.page);
  }
</script>

<nav class="pages panel" aria-label={t("pages")}>
  <div class="head">
    <h2>{t("pages")}</h2>
    <button type="button" class="secondary icon" id="page-add" disabled={!free} aria-label={t("addPage")} title={free ? t("addPage") : t("pageFull")} onclick={add}><Icon name="plus" /></button>
  </div>
  <ul>
    {#each tree as p, i (p.id)}
      <li>
        {#if p.depth}
          <span class="guides" aria-hidden="true">
            {#each guides[i].up as on}<i class:on></i>{/each}<i class="elbow" class:last={guides[i].last}></i>
          </span>
        {/if}
        <button type="button" class="item" class:selected={p.id === store.page} aria-current={p.id === store.page} data-page={p.id}
          onclick={() => store.open(p.id)}>{doc.pages[p.id].name || p.id.slice(0, 8)}</button>
      </li>
    {/each}
  </ul>
  <div class="foot">
    <button type="button" class="secondary wide" id="app-settings" onclick={() => (ui.settings = true)}>{t("settings")}</button>
  </div>
</nav>
