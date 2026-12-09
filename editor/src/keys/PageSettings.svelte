<script lang="ts">
  // The chosen card: name, programs, delete.
  import { api } from "../lib/api.svelte";
  import { addApp, deletePage, removeApp, renamePage } from "../lib/doc";
  import { t } from "../lib/i18n";
  import Icon from "../lib/Icon.svelte";
  import type { Store } from "../lib/store.svelte";

  let { store }: { store: Store } = $props();
  const doc = $derived(store.doc!);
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

  function remove() {
    asking = false;
    store.change(deletePage(doc, store.page));
  }
</script>

<section class="panel page-settings">
  <div class="field">
    <label for="page-name">{t("pageName")}</label>
    <div class="named">
      <input type="text" id="page-name" value={doc.pages[store.page]?.name ?? ""} onchange={(e) => store.change(renamePage(doc, store.page, e.currentTarget.value))} />
      {#if ruled}<button type="button" class="secondary icon" id="page-delete" aria-label={t("deletePage")} title={t("deletePage")} onclick={() => (asking = true)}><Icon name="trash" /></button>{/if}
    </div>
  </div>
  {#if asking}
    <p class="hint">{t("deletePageAsk")}</p>
    <div class="row"><button type="button" class="danger" id="page-delete-yes" onclick={remove}>{t("delete")}</button><button type="button" class="secondary" onclick={() => (asking = false)}>{t("importNo")}</button></div>
  {/if}
  {#if ruled}
    <div class="field">
      {#each apps as exe (exe)}
        <button type="button" class="secondary wide" data-app={exe} aria-label="{t("appRemove")} {exe}" title="{t("appRemove")} {exe}" onclick={() => store.change(removeApp(doc, store.page, exe))}><span class="exe">{exe}</span>×</button>
      {/each}
      <details id="app-add" bind:open={picking} ontoggle={() => picking && look()}>
        <summary class="secondary wide">{t("appAdd")}</summary>
        {#each offered as r (r.value)}<button type="button" class="item" data-offer={r.value} onclick={() => pick(r.value)}>{r.label}</button>{:else}<p class="hint">{t("appNone")}</p>{/each}
      </details>
    </div>
  {/if}
</section>
