<script lang="ts">
  // AI assistants (`deckd.exe --mcp`): off until switched on here.
  import { onMount } from "svelte";
  import { api } from "../lib/api.svelte";
  import { t } from "../lib/i18n";
  import Step from "./Step.svelte";

  type View = { on: boolean; exe: string };
  let v = $state.raw<View | null>(null);
  let problem = $state(""), busy = $state(false);

  async function set(box: HTMLInputElement) {
    busy = true;
    try {
      const r = await api("POST", "/api/mcp", { on: box.checked });
      problem = r.status === 200 ? "" : r.data.error || String(r.status);
      if (r.status === 200) v = r.data;
    } catch { /* the banner says the service is gone */ }
    box.checked = !!v?.on;
    busy = false;
  }
  onMount(() => {
    api("GET", "/api/mcp").then((r) => { if (r.status === 200) v = r.data; }).catch(() => {});
  });
</script>

<Step id="s-mcp" n="AI" extra>
  <h2>{t("mcp")}</h2>
  <label class="switch"><input type="checkbox" id="mcp-on" role="switch" checked={v?.on} disabled={busy || !v}
    onchange={(e) => set(e.currentTarget)}> <span>{t("mcpAllow")}</span></label>
  <p class="hint">{t("mcpWhat")}</p>
  {#if v?.on}
    <div id="mcp-how">
      <p class="hint">{t("mcpClaude")}</p>
      <p><code class="command">claude mcp add --scope user deckd -- "{v.exe}" --mcp</code></p>
      <p class="hint">{t("mcpOther")}</p>
    </div>
  {/if}
  <p class="st" class:bad={!!problem} id="mcp-st" role="status">{problem ? t("problem", problem) : ""}</p>
</Step>
