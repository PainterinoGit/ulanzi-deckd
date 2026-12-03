<script lang="ts">
  import Keys from "./keys/Keys.svelte";
  import { session } from "./lib/api.svelte";
  import { lang, t } from "./lib/i18n";
  import Icon from "./lib/Icon.svelte";
  import { createStore } from "./lib/store.svelte";
  import Setup from "./setup/Setup.svelte";

  const store = createStore();

  const read = () => (location.hash === "#keys" ? "keys" : "setup");
  let view = $state(read());
  document.documentElement.lang = lang;
</script>

<svelte:window onhashchange={() => (view = read())} />

<nav class="tabs">
  <a href="#keys" aria-current={view === "keys" ? "page" : undefined}>{t("tabKeys")}</a>
  <a href="#setup" aria-current={view === "setup" ? "page" : undefined}>{t("title")}</a>
</nav>
{#if session.expired}
  <div id="banner" role="alert"><Icon name="bad" />{t("expired")}</div>
{/if}
{#if view === "keys"}
  <Keys {store} />
{:else}
  <Setup />
{/if}
