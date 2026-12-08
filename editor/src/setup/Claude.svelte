<script lang="ts">
  // Claude Code: deckd's entries in its settings.json, written only on a click.
  import { onMount } from "svelte";
  import { api } from "../lib/api.svelte";
  import { t } from "../lib/i18n";

  type View = { found: boolean; connected: boolean };
  let v = $state.raw<View | null>(null);
  let problem = $state(""), busy = $state(false);

  async function set(on: boolean) {
    busy = true;
    try {
      const r = await api("POST", "/api/claude", { on });
      problem = r.status === 200 ? "" : r.data.error || String(r.status);
      if (r.status === 200) v = r.data;
    } catch { /* the banner says the service is gone */ }
    busy = false;
  }
  onMount(() => {
    api("GET", "/api/claude").then((r) => { if (r.status === 200) v = r.data; }).catch(() => {});
  });
</script>

<section class="panel claude" id="s-claude">
  <h2>{t("claude")}</h2>
  <p class="hint">{t("claudeWhat")}</p>
  {#if v && !v.found}<p class="st" id="claude-none">{t("claudeNone")}</p>{/if}
  {#if v?.connected}<p class="st" id="claude-on">{t("claudeOn")}</p>{/if}
  <div class="row"><button type="button" class="secondary" id="claude-go" disabled={busy || !v || (!v.found && !v.connected)}
    onclick={() => set(!v?.connected)}>{t(v?.connected ? "claudeDisconnect" : "claudeConnect")}</button></div>
  <p class="hint">{t("claudeChanges")}</p>
  <p class="st" class:bad={!!problem} id="claude-st" role="status">{problem ? t("problem", problem) : ""}</p>
</section>
