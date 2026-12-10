<script lang="ts">
  // Installed plugins and the catalogue. Everything from a plugin or a list is foreign text.
  import { untrack } from "svelte";
  import { api } from "../lib/api.svelte";
  import { t } from "../lib/i18n";
  import Store, { type Entry } from "./Store.svelte";

  type Installed = { id: string; folder: string; name: string; version: string; enabled: boolean; state: string | null; memory: number | null; reason?: string | null; problem: string | null; actions: number; html?: boolean; exe?: boolean };
  type View = { installed: Installed[]; ulanzi: { id: string; name: string; version: string }[]; node: boolean; browser?: number | null; webview?: boolean; job: { source: string; id: string; running: boolean; error: string | null } };

  let v = $state.raw<View | null>(null);
  let list = $state.raw<{ loading: boolean; entries: Entry[]; failed: string[] } | null>(null);
  let problem = $state(""), busy = $state(false);
  let tab = $state<"discover" | "installed">("discover");
  let ask = $state<{ text: string; yes: string; run: () => void } | null>(null);

  async function look() {
    const r = await api("GET", "/api/plugins");
    if (r.status === 200) v = r.data;
    if (!list || list.loading) {
      const c = await api("GET", "/api/plugins/catalogue");
      if (c.status === 200) list = c.data;
    }
  }
  async function send(what: string, body: unknown = {}) {
    busy = true;
    try {
      const r = await api("POST", `/api/plugins/${what}`, body);
      problem = r.status === 200 ? "" : t("problem", r.data.error || r.status);
      if (what === "catalogue" && r.status === 200) list = r.data;
      await look();
    } catch { /* the banner says the service is gone */ }
    busy = false;
  }
  $effect(() => untrack(() => {
    const again = () => void look().catch(() => {});
    again();
    const timer = setInterval(again, 2000);
    return () => clearInterval(timer);
  }));

  function toggle(p: Installed, box: HTMLInputElement) {
    if (!box.checked) return void send("enable", { id: p.id, on: false });
    // Stays off until the question is answered.
    box.checked = false;
    const cost = p.html ? " " + t("pluginHtmlCost") : "";
    ask = { text: t("pluginAskOn", p.name) + cost, yes: t("pluginOn"), run: () => void send("enable", { id: p.id, on: true }) };
  }
  const drop = (p: Installed) => (ask = { text: t("pluginAskRemove", p.name), yes: t("remove"), run: () => void send("remove", { id: p.id }) });

  const parts = (version: string) => version.split(".").map((n) => parseInt(n, 10) || 0);
  function newer(a: string, b: string) {
    const [x, y] = [parts(a), parts(b)];
    for (let i = 0; i < Math.max(x.length, y.length); i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0);
    return false;
  }
  const mine = (e: Entry) => v?.installed.find((p) => p.id === e.id || p.folder === e.folder || p.folder === e.id);
  const mb = (bytes: number) => Math.round(bytes / 1048576);
  const total = $derived((v?.installed.reduce((sum, p) => sum + (p.memory ?? 0), 0) ?? 0) + (v?.browser ?? 0));
  const working = (e: Entry) => v?.job.running && v.job.source === e.source && v.job.id === e.id;
</script>

{#snippet action(e: Entry)}
  {@const have = mine(e)}
  {#if working(e)}<span class="hint">{t("pluginLoading")}</span>
  {:else if !have}<button type="button" class="get" disabled={busy || v?.job.running} onclick={() => send("install", { source: e.source, id: e.id })}>{t("pluginInstall")}</button>
  <!-- The archive is frozen, and its version numbers do not compare with the manifests'. -->
  {:else if e.source !== "elgato" && newer(e.version, have.version)}<button type="button" class="secondary get" disabled={busy || v?.job.running} onclick={() => send("install", { source: e.source, id: e.id })}>{t("pluginUpdate")}</button>
  {:else}<span class="hint">{t("pluginInstalled")}</span>{/if}
{/snippet}

<main class="plugins">
  {#if problem}<p class="st bad" role="alert">{problem}</p>{/if}
  {#if v?.job.error}<p class="st bad" role="alert">{t("problem", v.job.error)}</p>{/if}
  {#if v && !v.node && v.installed.some((p) => !p.html && !p.exe)}
    <div class="step plain">
      <p class="st wait">{t("pluginNoNode")}</p>
      <div class="row"><button type="button" id="get-node" disabled={busy || v.job.running} onclick={() => send("node")}>{v.job.running && v.job.source === "node" ? t("pluginLoading") : t("pluginGetNode")}</button></div>
    </div>
  {/if}

  {#if v && v.webview === false && v.installed.some((p) => p.html)}
    <div class="step plain"><p class="st wait">{t("pluginNoWebview")}</p></div>
  {/if}

  <div class="tabs2" role="tablist">
    <button type="button" role="tab" class="secondary" id="tab-discover" aria-selected={tab === "discover"} onclick={() => (tab = "discover")}>{t("pluginDiscover")}</button>
    <button type="button" role="tab" class="secondary" id="tab-installed" aria-selected={tab === "installed"} onclick={() => (tab = "installed")}>{t("pluginInstalled")}{#if v?.installed.length} ({v.installed.length}){/if}</button>
  </div>

  <section class="step plain" id="installed" hidden={tab !== "installed"}>
    <h2>{t("pluginInstalled")}</h2>
    {#if total}<p class="hint" id="memory">{t("pluginTotal", mb(total))}{#if v?.browser} · {t("pluginBrowser", mb(v.browser))}{/if}</p>{/if}
    {#if v && !v.installed.length}<p class="hint">{t("pluginNone")}</p>{/if}
    {#each v?.installed ?? [] as p (p.id)}
      <div class="plugin">
        <div class="grow">
          <strong>{p.name || p.id}</strong> <span class="hint">{p.version}</span>{#if p.html} <span class="tag">HTML</span>{/if}{#if p.exe} <span class="tag">EXE</span>{/if}
          <p class="hint">
            {#if p.problem}{t("pluginUnsupported")}
            {:else if p.state === "running"}{p.html ? t("pluginRunningShared") : t("pluginRunning", mb(p.memory ?? 0))}
            {:else if p.state === "failed"}{t("pluginFailed")}{#if p.reason} {t("pluginReason", p.reason)}{/if}
            {:else if p.state}{t("pluginStarting")}
            {:else if p.enabled}{t("pluginIdle", p.name || p.id)}
            {:else}{t("pluginOffCount", p.actions)}{/if}
          </p>
          {#if p.html}<p class="hint">{t("pluginHtmlCost")}</p>{/if}
        </div>
        <label class="switch"><input type="checkbox" role="switch" id="on-{p.id}" checked={p.enabled} disabled={busy || !!p.problem} onchange={(e) => toggle(p, e.currentTarget)} /> <span class="sr-only">{t("pluginOn")}: {p.name}</span></label>
        <button type="button" class="secondary" id="remove-{p.id}" disabled={busy} onclick={() => drop(p)}>{t("remove")}</button>
      </div>
    {/each}
    <div class="row"><button type="button" class="secondary" id="plugin-file" disabled={busy} onclick={() => send("file")}>{t("pluginFile")}</button></div>
  </section>

  <section class="step plain" id="discover" hidden={tab !== "discover"}>
    <h2>{t("pluginDiscover")}</h2>
    <p class="hint">{t("pluginSources")}</p>
    {#if !list || list.loading}<p class="st wait">{t("pluginListLoading")}</p>{/if}
    {#each list?.failed ?? [] as source}<p class="st bad">{t("pluginSourceDown", t("source_" + source))}</p>{/each}
    {#if list?.failed.length}<div class="row"><button type="button" class="secondary" disabled={busy} onclick={() => send("catalogue")}>{t("pluginRetry")}</button></div>{/if}
    <Store entries={list?.entries ?? []} {action} />
  </section>
</main>

{#if ask}
  <div class="veil">
    <div class="dialog" id="plugin-ask" role="alertdialog" aria-labelledby="plugin-ask-text">
      <p id="plugin-ask-text">{ask.text}</p>
      <div class="row">
        <button type="button" id="ask-yes" onclick={() => { const run = ask!.run; ask = null; run(); }}>{ask.yes}</button>
        <button type="button" class="secondary" id="ask-no" onclick={() => (ask = null)}>{t("importNo")}</button>
      </div>
    </div>
  </div>
{/if}
