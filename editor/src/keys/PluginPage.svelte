<script module lang="ts">
  // One after the other: a late "close" must not end the page that was just opened.
  let line: Promise<unknown> = Promise.resolve();
  function inTurn<T>(send: () => Promise<T>): Promise<T> {
    const next = line.then(send, send);
    line = next.catch(() => {});
    return next;
  }
</script>

<script lang="ts">
  import type { Snippet } from "svelte";
  import { onDestroy, untrack } from "svelte";
  import { api } from "../lib/api.svelte";
  import { t } from "../lib/i18n";

  /** The settings of a key deckd does not know itself; `unknown` is shown if no plugin has the action. */
  let { page, slot, dirty, unknown }: { page: string; slot: string; dirty: boolean; unknown: Snippet } = $props();
  let url = $state("");
  let why = $state("");
  let asked = false;
  let gone = false;

  async function ask() {
    // The service opens what the file has: not before it is saved. An open page is kept.
    if (dirty && !url) return;
    asked = true;
    try {
      const r = await inTurn(() => api("POST", "/api/editor/plugin/open", { page, slot }));
      if (gone) return;
      url = r.data.url ?? "";
      why = url ? "" : (r.data.why ?? "missing");
    } catch {
      // The window says itself that the service is gone.
    }
  }
  $effect(() => {
    dirty;
    untrack(ask);
  });
  const timer = setInterval(ask, 10000);
  onDestroy(() => {
    gone = true;
    clearInterval(timer);
    if (asked) inTurn(() => api("POST", "/api/editor/plugin/close", {})).catch(() => {});
  });

  const reasons: Record<string, "pluginOff" | "pluginNoPage" | "pluginStopped" | "pluginNoDeck"> = { off: "pluginOff", nopage: "pluginNoPage", notrunning: "pluginStopped", nodeck: "pluginNoDeck" };
</script>

{#if url}
  <iframe class="plugin" title={t("pluginSettings")} src={url} sandbox="allow-scripts allow-same-origin allow-forms" referrerpolicy="no-referrer"></iframe>
{:else if reasons[why]}
  <p class="hint">{t(reasons[why])}</p>
{:else}
  {@render unknown()}
  {#if dirty}<p class="hint">{t("saveFirstPlugin")}</p>{/if}
{/if}
