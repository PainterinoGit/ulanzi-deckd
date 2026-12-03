<script lang="ts">
  import { onMount } from "svelte";
  import { api, session } from "../lib/api.svelte";
  import { deleteKey, pasteKey, type Action, type Key } from "../lib/doc";
  import { t } from "../lib/i18n";
  import Status from "../lib/Status.svelte";
  import { createStore } from "../lib/store.svelte";
  import Grid from "./Grid.svelte";
  import Pages from "./Pages.svelte";

  const store = createStore();
  let catalog = $state.raw<Action[]>([]);
  let selected = $state("0_0");
  let copied: Key | undefined;
  let takingOver = $state(false), takeError = $state("");

  onMount(() => {
    const quiet = (p: Promise<unknown>) => p.catch(() => {});
    quiet(api("GET", "/api/editor/catalog").then((r) => (catalog = Array.isArray(r.data) ? r.data : [])));
    quiet(store.load());
    const timer = setInterval(() => !session.expired && quiet(store.check()), 2000);
    return () => clearInterval(timer);
  });

  async function takeOver() {
    takingOver = true;
    takeError = "";
    try {
      const r = await api("POST", "/api/profile/import", { replace: false });
      if (r.status !== 200) takeError = t("problem", r.data.error || r.status);
      await store.load();
    } catch { /* banner shown */ }
    takingOver = false;
  }

  function keyboard(e: KeyboardEvent) {
    // Text fields keep their own copy, paste and undo.
    if (!store.doc || (e.target as Element)?.closest?.("input, textarea, select")) return;
    const letter = e.ctrlKey ? e.key.toLowerCase() : "";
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

<fieldset class="plain" disabled={session.expired}>
  {#if store.source === "ulanzi"}
    <div class="offer">
      <p>{t("importHint")}</p>
      <button type="button" id="take-over" disabled={takingOver} onclick={takeOver}>{t("importGo")}</button>
      <Status cls="bad" text={takeError} />
    </div>
  {:else if store.doc}
    {#if store.conflict}<p class="note" role="alert">{t("changedElsewhere")}</p>{/if}
    <div class="editor">
      <Pages {store} />
      <div class="deck">
        <Grid {store} {catalog} bind:selected />
        <div class="row">
          <button type="button" class="secondary" id="undo" disabled={!store.canUndo} onclick={() => store.undo()}>↶ {t("undo")}</button>
          <button type="button" class="secondary" id="redo" disabled={!store.canRedo} onclick={() => store.redo()}>↷ {t("redo")}</button>
          <span class="saved" role="status">{store.error ? t("problem", store.error) : store.saving ? t("saving") : t("saved")}</span>
        </div>
        <p class="hint">{t("gridHint")}</p>
      </div>
    </div>
  {:else if store.source !== undefined}
    <p class="offer">{store.error ? t("ownBroken") + " " + store.error : t("profileNone")}</p>
  {/if}
</fieldset>
