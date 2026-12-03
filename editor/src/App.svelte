<script lang="ts">
  import { session } from "./lib/api.svelte";
  import { lang, t } from "./lib/i18n";
  import Icon from "./lib/Icon.svelte";
  import Setup from "./setup/Setup.svelte";

  const read = () => (location.hash === "#keys" ? "keys" : "setup");
  let view = $state(read());
  document.documentElement.lang = lang;
</script>

<svelte:window onhashchange={() => (view = read())} />

{#if session.expired}
  <div id="banner" role="alert"><Icon name="bad" />{t("expired")}</div>
{/if}
{#if view === "setup"}
  <Setup />
{/if}
