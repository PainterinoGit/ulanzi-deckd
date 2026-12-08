<script lang="ts">
  import { onMount } from "svelte";
  import { api, session, ui } from "../lib/api.svelte";
  import { addFolder, addKey, deleteKey, FOLDER, pasteKey, SCREEN, type Action, type Key } from "../lib/doc";
  import { localCatalog, t } from "../lib/i18n";
  import Icon from "../lib/Icon.svelte";
  import Status from "../lib/Status.svelte";
  import type { Store } from "../lib/store.svelte";
  import ActionList from "./ActionList.svelte";
  import Canvas from "./Canvas.svelte";
  import ClockPanel from "./ClockPanel.svelte";
  import DeviceBar from "./DeviceBar.svelte";
  import Grid from "./Grid.svelte";
  import Pages from "./Pages.svelte";
  import Settings from "./Settings.svelte";
  import Claude from "../setup/Claude.svelte";

  // Owned by App: undo lasts as long as the window, across views.
  let { store }: { store: Store } = $props();
  let catalog = $state.raw<Action[]>([]);
  let selected = $state("0_0");
  let copied: Key | undefined;
  let takingOver = $state(false), takeError = $state("");
  let view = $state<"keys" | "canvas">("keys");

  onMount(() => {
    const quiet = (p: Promise<unknown>) => p.catch(() => {});
    quiet(api("GET", "/api/editor/catalog").then((r) => (catalog = Array.isArray(r.data) ? localCatalog(r.data) : [])));
    quiet(store.source === undefined ? store.load() : store.check());
    const timer = setInterval(() => !session.expired && quiet(store.check()), 2000);
    return () => clearInterval(timer);
  });

  async function takeOver() {
    takingOver = true;
    takeError = "";
    try {
      const r = await api("POST", "/api/profile/import", {});
      if (r.status !== 200) takeError = t("problem", r.data.error || r.status);
      await store.load();
    } catch { /* banner shown */ }
    takingOver = false;
  }

  const hasClaude = $derived(Object.values(store.doc?.pages[store.page]?.keys ?? {}).some((k) => k.action.startsWith("com.deckd.claude.")));

  // The place a used key refused an action; the note goes with the next place or page.
  let refused = $state("");
  const note = $derived(refused === `${store.page}/${selected}` ? t("keyUsed") : "");

  /** Click and drop alike: never over a key that is already there. */
  function add(slot: string, a: Action) {
    const doc = store.doc!;
    if (doc.pages[store.page]?.keys[slot]) {
      refused = `${store.page}/${slot}`;
      return;
    }
    refused = "";
    store.change(a.id === FOLDER ? addFolder(doc, store.page, slot, a.name, t("backKey")).doc : addKey(doc, store.page, slot, a));
  }

  function keyboard(e: KeyboardEvent) {
    if (store.doc && e.ctrlKey && e.key.toLowerCase() === "s") {
      e.preventDefault();
      // What is still being typed belongs to the save.
      (document.activeElement as HTMLElement | null)?.blur?.();
      store.save();
      return;
    }
    // Text fields keep their own copy, paste and undo.
    if (!store.doc || (e.target as Element)?.closest?.("input, textarea, select")) return;
    const letter = e.ctrlKey ? e.key.toLowerCase() : "";
    // The canvas shows no selected key, so only undo and redo reach the document.
    if (view === "canvas" && letter !== "z" && letter !== "y") return;
    const here = store.doc.pages[store.page]?.keys[selected];
    if (e.key === "Delete") store.change(deleteKey(store.doc, store.page, selected));
    else if (letter === "c" && here) copied = here;
    else if (letter === "v" && copied) store.change(pasteKey(store.doc, store.page, selected, copied));
    else if (letter === "z") store.undo();
    else if (letter === "y") store.redo();
    else return;
    e.preventDefault();
  }
</script>

<svelte:window onkeydown={keyboard} />

{#snippet views()}
  <div class="views" role="group" aria-label={t("view")}>
    <button type="button" id="view-keys" aria-current={view === "keys"} onclick={() => (view = "keys")}>{t("tabKeys")}</button>
    <button type="button" id="view-canvas" aria-current={view === "canvas"} onclick={() => (view = "canvas")}>{t("viewCanvas")}</button>
  </div>
{/snippet}

{#snippet history()}
  <button type="button" class="secondary icon" id="undo" disabled={!store.canUndo} aria-label={t("undo")} title="{t('undo')} ({t('ctrl')}+Z)" onclick={() => store.undo()}><Icon name="undo" /></button>
  <button type="button" class="secondary icon" id="redo" disabled={!store.canRedo} aria-label={t("redo")} title="{t('redo')} ({t('ctrl')}+Y)" onclick={() => store.redo()}><Icon name="redo" /></button>
{/snippet}

<fieldset class="plain main" disabled={session.expired}>
  {#if store.source === "ulanzi"}
    <div class="offer">
      <p>{t("importHint")}</p>
      <button type="button" id="take-over" disabled={takingOver} onclick={takeOver}>{t("importGo")}</button>
      <Status cls="bad" text={takeError} />
      <button type="button" class="secondary" id="app-settings" onclick={() => (ui.settings = true)}>{t("settings")}</button>
    </div>
  {:else if store.doc}
    {#if store.external}
      <div class="note" role="alert">
        <span>{t("externalEdit")}</span>
        <button type="button" class="secondary" id="external-reload" onclick={() => store.discard()}>{t("reload")}</button>
        <button type="button" class="secondary" id="external-overwrite" onclick={() => store.overwrite()}>{t("overwrite")}</button>
      </div>
    {:else if store.conflict}<p class="note" role="alert">{t("changedElsewhere")}</p>{/if}
    <div class="editor" class:wide={view === "canvas"}>
      <Pages {store} />
      {#if view === "canvas"}
        <Canvas {store} {catalog} lead={views} tail={history} onopen={(page) => { store.open(page); view = "keys"; }} />
      {:else}
      <div class="deck">
        <div class="toolbar">
          {@render views()}
          <h2>{store.doc.pages[store.page]?.name}</h2>
          {@render history()}
        </div>
        <Grid {store} {catalog} bind:selected onadd={add} />
        <p class="hint refused" role="status">{note}</p>
        <p class="hint">{t("gridHint")}</p>
        <DeviceBar {store} />
        {#if hasClaude}<Claude />{/if}
      </div>
      <aside class="inspector">
        {#if selected === SCREEN}
          <ClockPanel {store} />
        {:else if store.doc.pages[store.page]?.keys[selected]}
          <Settings {store} {catalog} {selected} />
        {:else}
          <ActionList {catalog} onadd={(a) => add(selected, a)} />
        {/if}
      </aside>
      {/if}
    </div>
  {:else if store.source !== undefined}
    <div class="offer">
      <p>{store.error ? t("ownBroken") + " " + store.error : t("profileNone")}</p>
      <button type="button" class="secondary" id="app-settings" onclick={() => (ui.settings = true)}>{t("settings")}</button>
    </div>
  {/if}
</fieldset>
