<script lang="ts">
  import { ui } from "../lib/api.svelte";
  import { addFolder, deletePage, pageTree, renamePage, SLOTS } from "../lib/doc";
  import { t } from "../lib/i18n";
  import Icon from "../lib/Icon.svelte";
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

<nav class="pages panel" aria-label={t("pages")}>
  <div class="head">
    <h2>{t("pages")}</h2>
    <button type="button" class="secondary icon" id="page-add" disabled={!free} aria-label={t("addPage")} title={free ? t("addPage") : t("pageFull")} onclick={add}><Icon name="plus" /></button>
  </div>
  <ul>
    {#each tree as p (p.id)}
      <li style:padding-left="{p.depth * 14}px">
        <button type="button" class="item" class:selected={p.id === store.page} aria-current={p.id === store.page} data-page={p.id}
          onclick={() => store.open(p.id)}>{doc.pages[p.id].name || p.id.slice(0, 8)}</button>
      </li>
    {/each}
  </ul>
  <div class="foot">
    <div class="field">
      <label for="page-name">{t("pageName")}</label>
      <input type="text" id="page-name" value={doc.pages[store.page]?.name ?? ""} onchange={(e) => store.change(renamePage(doc, store.page, e.currentTarget.value))} />
    </div>
    {#if store.page !== doc.start_page}
      {#if asking}
        <p class="hint">{t("deletePageAsk")}</p>
        <div class="row"><button type="button" class="danger" id="page-delete-yes" onclick={remove}>{t("delete")}</button><button type="button" class="secondary" onclick={() => (asking = false)}>{t("importNo")}</button></div>
      {:else}
        <button type="button" class="secondary wide" id="page-delete" onclick={() => (asking = true)}><Icon name="trash" />{t("deletePage")}</button>
      {/if}
    {/if}
    <button type="button" class="secondary wide" id="app-settings" onclick={() => (ui.settings = true)}>{t("settings")}</button>
  </div>
</nav>
