<script lang="ts">
  import { addFolder, deletePage, pageTree, renamePage, SLOTS } from "../lib/doc";
  import { t } from "../lib/i18n";
  import type { Store } from "../lib/store.svelte";

  let { store }: { store: Store } = $props();
  const doc = $derived(store.doc!);
  const tree = $derived(pageTree(doc));
  const free = $derived(SLOTS.find((s) => !doc.pages[store.page]?.keys[s]));
  let asking = $state(false);
  $effect(() => {
    store.page;
    asking = false;
  });

  function add() {
    if (!free) return;
    const made = addFolder(doc, store.page, free, t("newPage"), t("backKey"));
    store.change(made.doc);
    store.open(made.page);
  }
  function remove() {
    asking = false;
    store.change(deletePage(doc, store.page));
  }
</script>

<nav class="pages" aria-label={t("pages")}>
  <h2>{t("pages")}</h2>
  <ul>
    {#each tree as p (p.id)}
      <li style:padding-left="{p.depth * 14}px">
        <button type="button" class="page" class:selected={p.id === store.page} aria-current={p.id === store.page} data-page={p.id}
          onclick={() => store.open(p.id)}>{doc.pages[p.id].name || p.id.slice(0, 8)}</button>
      </li>
    {/each}
  </ul>
  <button type="button" class="secondary" id="page-add" disabled={!free} onclick={add}>{t("addPage")}</button>
  <div class="field">
    <label for="page-name">{t("pageName")}</label>
    <input type="text" id="page-name" value={doc.pages[store.page]?.name ?? ""} onchange={(e) => store.change(renamePage(doc, store.page, e.currentTarget.value))} />
  </div>
  {#if store.page !== doc.start_page}
    {#if asking}
      <p class="hint">{t("deletePageAsk")}</p>
      <div class="row"><button type="button" id="page-delete-yes" onclick={remove}>{t("delete")}</button><button type="button" class="secondary" onclick={() => (asking = false)}>{t("importNo")}</button></div>
    {:else}
      <button type="button" class="secondary" id="page-delete" onclick={() => (asking = true)}>{t("deletePage")}</button>
    {/if}
  {/if}
</nav>
