<script lang="ts">
  // Installed plugins and the catalogue. Everything from a plugin or a list is foreign text.
  import { untrack } from "svelte";
  import { api } from "../lib/api.svelte";
  import { t } from "../lib/i18n";

  type Installed = { id: string; folder: string; name: string; version: string; enabled: boolean; state: string | null; memory: number | null; reason?: string | null; problem: string | null; actions: number; html?: boolean };
  type Entry = { source: string; id: string; folder: string | null; name: string; author: string; description: string; version: string; size: string };
  type View = { installed: Installed[]; ulanzi: { id: string; name: string; version: string }[]; node: boolean; browser?: number | null; webview?: boolean; job: { source: string; id: string; running: boolean; error: string | null } };
  const SHOWN = 60;

  let v = $state.raw<View | null>(null);
  let list = $state.raw<{ loading: boolean; entries: Entry[]; failed: string[] } | null>(null);
  let search = $state(""), problem = $state(""), busy = $state(false);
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
  const found = $derived((list?.entries ?? []).filter((e) => `${e.name} ${e.author} ${e.description}`.toLowerCase().includes(search.trim().toLowerCase())));
  const copyable = $derived(v?.ulanzi.filter((u) => !v!.installed.some((p) => p.id === u.id)) ?? []);
  const working = (e: Entry) => v?.job.running && v.job.source === e.source && v.job.id === e.id;
</script>

<main class="plugins">
  {#if problem}<p class="st bad" role="alert">{problem}</p>{/if}
  {#if v?.job.error}<p class="st bad" role="alert">{t("problem", v.job.error)}</p>{/if}
  {#if v && !v.node && v.installed.some((p) => !p.html)}
    <div class="step plain">
      <p class="st wait">{t("pluginNoNode")}</p>
      <div class="row"><button type="button" id="get-node" disabled={busy || v.job.running} onclick={() => send("node")}>{v.job.running && v.job.source === "node" ? t("pluginLoading") : t("pluginGetNode")}</button></div>
    </div>
  {/if}

  {#if v && v.webview === false && v.installed.some((p) => p.html)}
    <div class="step plain"><p class="st wait">{t("pluginNoWebview")}</p></div>
  {/if}

  <section class="step plain" id="installed">
    <h2>{t("pluginInstalled")}</h2>
    {#if total}<p class="hint" id="memory">{t("pluginTotal", mb(total))}{#if v?.browser} · {t("pluginBrowser", mb(v.browser))}{/if}</p>{/if}
    {#if v && !v.installed.length}<p class="hint">{t("pluginNone")}</p>{/if}
    {#each v?.installed ?? [] as p (p.id)}
      <div class="plugin">
        <div class="grow">
          <strong>{p.name || p.id}</strong> <span class="hint">{p.version}</span>{#if p.html} <span class="tag">HTML</span>{/if}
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
    {#if copyable.length}
      <div id="from-ulanzi">
        <h3>{t("pluginFromUlanzi")}</h3>
        {#each copyable as u (u.id)}
          <div class="plugin"><div class="grow">{u.name || u.id} <span class="hint">{u.version}</span></div>
            <button type="button" class="secondary" disabled={busy} onclick={() => send("copy", { id: u.id })}>{t("pluginCopy")}</button></div>
        {/each}
      </div>
    {/if}
  </section>

  <section class="step plain" id="discover">
    <h2>{t("pluginDiscover")}</h2>
    <p class="hint">{t("pluginSources")}</p>
    <div class="field"><label class="sr-only" for="plugin-search">{t("pluginSearch")}</label><input type="text" id="plugin-search" placeholder={t("pluginSearch")} bind:value={search} /></div>
    {#if !list || list.loading}<p class="st wait">{t("pluginListLoading")}</p>{/if}
    {#each list?.failed ?? [] as source}<p class="st bad">{t("pluginSourceDown", t("source_" + source))}</p>{/each}
    {#if list?.failed.length}<div class="row"><button type="button" class="secondary" disabled={busy} onclick={() => send("catalogue")}>{t("pluginRetry")}</button></div>{/if}
    <div id="found">
      {#each found.slice(0, SHOWN) as e (e.source + e.id)}
        {@const have = mine(e)}
        <div class="plugin">
          <div class="grow">
            <strong>{e.name}</strong> <span class="tag">{t("source_" + e.source)}</span>
            <p class="hint">{[e.author, e.version, e.size].filter(Boolean).join(" · ")}</p>
            {#if e.description}<p class="hint">{e.description}</p>{/if}
          </div>
          {#if working(e)}<span class="hint">{t("pluginLoading")}</span>
          {:else if !have}<button type="button" disabled={busy || v?.job.running} onclick={() => send("install", { source: e.source, id: e.id })}>{t("pluginInstall")}</button>
          {:else if newer(e.version, have.version)}<button type="button" class="secondary" disabled={busy || v?.job.running} onclick={() => send("install", { source: e.source, id: e.id })}>{t("pluginUpdate")}</button>
          {:else}<span class="hint">{t("pluginInstalled")}</span>{/if}
        </div>
      {/each}
    </div>
    {#if found.length > SHOWN}<p class="hint">{t("pluginMore", found.length - SHOWN)}</p>{/if}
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
