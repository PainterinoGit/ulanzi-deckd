<script lang="ts">
  import { api, ui } from "../lib/api.svelte";
  import { addApp, addFolder, deletePage, pageTree, removeApp, renamePage, SLOTS } from "../lib/doc";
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

  const apps = $derived(doc.pages[store.page]?.apps ?? []);
  let running = $state<{ value: string; label: string }[]>([]);
  const offered = $derived(running.filter((r) => !apps.some((a) => a.toLowerCase() === r.value.toLowerCase())));
  // Asked again on opening: a program started meanwhile should be there.
  async function look() {
    const r = await api("GET", "/api/editor/list/apps");
    if (r.status === 200) running = r.data.items;
  }
  const ruled = $derived(store.page !== doc.start_page);
  $effect(() => {
    store.page;
    if (ruled) void look();
  });
  let picking = $state(false);
  $effect(() => {
    store.page;
    picking = false;
  });
  function pick(exe: string) {
    picking = false;
    store.change(addApp(doc, store.page, exe));
  }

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
    {#if ruled}
      <div class="field">
        <span>{t("appsFor")}</span>
        {#each apps as exe (exe)}
          <button type="button" class="secondary wide" data-app={exe} aria-label="{t("appRemove")} {exe}" title="{t("appRemove")} {exe}" onclick={() => store.change(removeApp(doc, store.page, exe))}><span class="exe">{exe}</span>×</button>
        {/each}
        <details id="app-add" bind:open={picking} ontoggle={() => picking && look()}>
          <summary>{t("appAdd")}</summary>
          {#each offered as r (r.value)}<button type="button" class="item" data-offer={r.value} onclick={() => pick(r.value)}>{r.label}</button>{/each}
        </details>
      </div>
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
