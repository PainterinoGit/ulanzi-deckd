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
    restarting = r.status === 200;
    st = restarting ? { bad: false, text: t("updateRestarting", r.data.version) } : { bad: true, text: t("problem", r.data.error || r.status) };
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
    });
  });
</script>

<Step id="s-update" n="↑" extra>
  <h2>{t("update")}</h2>
  <p class="hint">{t("updateCurrent", current)}</p>
  <div class="row">
    <button type="button" class="secondary" id="update-check" disabled={busy || restarting} onclick={() => run(look)}>{t("updateCheck")}</button>
    {#if latest}<button type="button" id="update-install" disabled={busy || restarting || unsaved} onclick={install}>{t("updateInstall", latest)}</button>{/if}
  </div>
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
