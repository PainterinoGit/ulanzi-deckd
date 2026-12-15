<script lang="ts">
  import { onMount } from "svelte";
  import AppSettings from "./keys/AppSettings.svelte";
  import UpdateAsk from "./keys/UpdateAsk.svelte";
  import Keys from "./keys/Keys.svelte";
  import Plugins from "./plugins/Plugins.svelte";
  import { api, session, ui } from "./lib/api.svelte";
  import { language, onLanguage, setLanguage, t } from "./lib/i18n";
  import Icon from "./lib/Icon.svelte";
  import { refresh } from "./lib/update.svelte";
  import { createStore } from "./lib/store.svelte";
  import type { Drafts } from "./setup/drafts";
  import Setup from "./setup/Setup.svelte";

  const store = createStore();
  // What was typed in the setup stays while the other view is open (never the secret).
  const drafts: Drafts = $state({ discordId: "", devices: [], discordLoggedIn: false });
  const read = () => (location.hash === "#keys" ? "keys" : location.hash === "#plugins" ? "plugins" : "setup");
  let view = $state(read());
  let closing = $state(false);
  let lang = $state(language());
  $effect(() => void (document.documentElement.lang = lang));
  onLanguage((l) => (lang = l));
  onMount(() => void api("GET", "/api/status").then((r) => setLanguage(r.data?.language === "de" ? "de" : "en")).catch(() => {}));

  // deckd checks GitHub in the background; the window asks what it found now and then.
  onMount(() => {
    const look = () => void refresh().catch(() => {});
    look();
    const timer = setInterval(look, 10 * 60 * 1000);
    return () => clearInterval(timer);
  });

  /** Ends deckd's window; a browser tab can only be closed by hand. */
  function leave() {
    const ipc = (window as any).ipc;
    if (ipc) ipc.postMessage("close");
    else window.close();
  }
  // The window asks this before it closes: "close", "wait" (a save is on its way) or "ask" (we ask the user).
  (window as any).__deckdClose = () => {
    if (store.saving) return "wait";
    if (!store.dirty || session.expired) return "close";
    closing = true;
    return "ask";
  };
  async function saveAndLeave() {
    await store.save();
    if (store.dirty) closing = false;
    else leave();
  }
</script>

<svelte:window onhashchange={() => (view = read())} onbeforeunload={(e) => { if (store.dirty && !(window as any).ipc) e.preventDefault(); }} />

{#key lang}
<div class="app">
  <header class="topbar">
    <strong class="brand">deckd</strong>
    <nav class="tabs">
      <a href="#keys" aria-current={view === "keys" ? "page" : undefined}>{t("tabKeys")}</a>
      <a href="#plugins" aria-current={view === "plugins" ? "page" : undefined}>{t("tabPlugins")}</a>
      <a href="#setup" aria-current={view === "setup" ? "page" : undefined}>{t("title")}</a>
    </nav>
    <div class="saving">
      {#if store.doc}
        <span class="saved" class:pending={store.dirty} role="status">{store.error ? t("problem", store.error) : store.saving ? t("saving") : store.dirty ? t("unsaved") : t("saved")}</span>
        <button type="button" class="secondary" id="discard" disabled={!store.dirty || store.saving} onclick={() => store.discard()}>{t("discard")}</button>
        <button type="button" id="save" disabled={!store.dirty || store.saving || session.expired} onclick={() => store.save()}>{t("save")}</button>
      {/if}
    </div>
  </header>
  {#if session.expired}
    <div id="banner" role="alert"><Icon name="bad" />{t("expired")}</div>
  {/if}
  {#if view === "keys"}
    <Keys {store} />
  {:else if view === "plugins"}
    <div class="scroll"><Plugins /></div>
  {:else}
    <div class="scroll"><Setup {drafts} unsaved={!!store.doc && store.dirty} /></div>
  {/if}
  {#if ui.settings}
    <AppSettings {store} />
  {/if}
  <UpdateAsk unsaved={!!store.doc && store.dirty} />
  {#if closing}
    <div class="veil">
      <div class="dialog" id="close-ask" role="alertdialog" aria-labelledby="close-text">
        <p id="close-text">{t("closeAsk")}</p>
        <div class="row">
          <button type="button" id="close-save" onclick={saveAndLeave}>{t("closeSave")}</button>
          <button type="button" class="secondary" id="close-discard" onclick={leave}>{t("closeDiscard")}</button>
          <button type="button" class="secondary" id="close-cancel" onclick={() => (closing = false)}>{t("importNo")}</button>
        </div>
      </div>
    </div>
  {/if}
</div>
{/key}
