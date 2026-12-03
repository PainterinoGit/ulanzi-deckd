<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "../lib/api.svelte";
  import { t } from "../lib/i18n";
  import Step from "./Step.svelte";

  // `unsaved`: installing restarts deckd, which would lose changes in the keys view.
  let { unsaved }: { unsaved: boolean } = $props();
  let current = $state(""), stored = $state(false), token = $state("");
  let latest = $state<string | null>(null);
  let busy = $state(false), restarting = $state(false);
  let st = $state({ bad: false, text: "" });
  let job = $state.raw<{ running: boolean; done: number; total: number; speed: number; installed: string | null; error: string | null } | null>(null);
  const mb = (n: number) => (n / 1048576).toFixed(1);

  /** One look at the download; the restart is asked for once it is in place. */
  async function look_job() {
    const r = await api("GET", "/api/update/progress");
    // A failed look during a download is tried again.
    if (r.status !== 200) return void (job = job && { ...job });
    const p = r.data;
    if (p.running) {
      job = p;
      st = { bad: false, text: p.total ? t("updateProgress", Math.floor((100 * p.done) / p.total), mb(p.done), mb(p.total), mb(p.speed)) : t("updateLoading") };
      return;
    }
    job = null;
    if (p.error) st = { bad: true, text: t("problem", p.error) };
    if (p.installed) {
      const f = await api("POST", "/api/update/finish", {});
      restarting = f.status === 200;
      st = restarting ? { bad: false, text: t("updateRestarting", p.installed) } : { bad: true, text: t("problem", f.data.error || f.status) };
    }
  }
  $effect(() => {
    if (!job?.running) return;
    const timer = setTimeout(() => look_job().catch(() => (job = job && { ...job })), 500);
    return () => clearTimeout(timer);
  });

  async function look() {
    const r = await api("POST", "/api/update/check", {});
    latest = r.status === 200 ? r.data.latest : null;
    if (r.status !== 200) st = { bad: true, text: t("problem", r.data.error || r.status) };
    else st = { bad: false, text: latest ? t("updateFound", latest) : t("upToDate") };
  }
  async function run(job: () => Promise<void>) {
    busy = true;
    try {
      await job();
    } catch { /* the banner says the service is gone */ }
    busy = false;
  }
  const install = () => run(async () => {
    st = { bad: false, text: t("updateLoading") };
    const r = await api("POST", "/api/update/install", {});
    if (r.status !== 200) return void (st = { bad: true, text: t("problem", r.data.error || r.status) });
    await look_job();
  });
  const save = (value: string) => run(async () => {
    const r = await api("POST", "/api/update/token", { token: value });
    token = "";
    if (r.status !== 200) st = { bad: true, text: t("problem", r.data.error || r.status) };
    else stored = r.data.token;
  });

  onMount(() => {
    run(async () => {
      const r = await api("GET", "/api/update");
      if (r.status !== 200) return;
      [current, stored] = [r.data.current, r.data.token];
      // A download started before the window was reopened.
      const p = await api("GET", "/api/update/progress");
      if (p.data.running || p.data.installed) await look_job();
    });
  });
</script>

<Step id="s-update" n="↑" extra>
  <h2>{t("update")}</h2>
  <p class="hint">{t("updateCurrent", current)}</p>
  <div class="row">
    <button type="button" class="secondary" id="update-check" disabled={busy || restarting} onclick={() => run(look)}>{t("updateCheck")}</button>
    {#if latest}<button type="button" id="update-install" disabled={busy || !!job || restarting || unsaved} onclick={install}>{t("updateInstall", latest)}</button>{/if}
  </div>
  {#if job}<progress id="update-bar" max={job.total || undefined} value={job.total ? job.done : undefined} aria-label={t("update")}></progress>{/if}
  {#if latest && unsaved}<p class="hint">{t("updateUnsaved")}</p>{/if}
  <p class="st" class:bad={st.bad} id="update-st" role="status">{st.text}</p>
  <div class="field"><label for="update-token">{t("updateToken")}{stored ? ` – ${t("updateTokenStored")}` : ""}</label>
    <input type="password" id="update-token" autocomplete="off" spellcheck="false" bind:value={token} /></div>
  <div class="row">
    <button type="button" class="secondary" id="update-token-save" disabled={busy || !token.trim()} onclick={() => save(token)}>{t("updateTokenSave")}</button>
    {#if stored}<button type="button" class="secondary" id="update-token-remove" disabled={busy} onclick={() => save("")}>{t("remove")}</button>{/if}
  </div>
  <p class="hint">{t("updateTokenHint")} <a href="https://github.com/settings/personal-access-tokens/new" target="_blank" rel="noreferrer">github.com/settings/personal-access-tokens</a></p>
</Step>
