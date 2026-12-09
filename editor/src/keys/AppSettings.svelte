<script lang="ts">
  // deckd itself: language, profiles, log, autostart. Everything here works at once, without "Save".
  import { onMount } from "svelte";
  import { api, ui } from "../lib/api.svelte";
  import { language, setLanguage, t, type Language } from "../lib/i18n";
  import type { Store } from "../lib/store.svelte";
  import DeviceBar from "./DeviceBar.svelte";

  type Profile = { id: string; name: string };
  let { store }: { store: Store } = $props();
  let profiles = $state.raw<Profile[]>([]);
  let autostart = $state(false), detailed = $state(false);
  let newName = $state(""), renaming = $state<string | null>(null), renamed = $state(""), deleting = $state<string | null>(null);
  let busy = $state(false), text = $state(""), bad = $state(false);
  // Switching would throw unsaved changes away.
  const locked = $derived(busy || store.dirty || store.saving);
  // By name, so a row stays where it is when another profile is switched on.
  const rows = $derived([...profiles].sort((a, b) => a.name.localeCompare(b.name)));

  // The profile the deck runs: the service lists the active one first with an empty id.
  const active = $derived(profiles.find((p) => p.id === "") ?? profiles[0]);

  let selected = $state("");
  const chosen = $derived(profiles.find((p) => p.id === selected) ?? active);

  const say = (message: string, problem = false) => ((text = message), (bad = problem));
  /** One request; its problem is shown, a gone service is the banner's matter. */
  async function ask(path: string, body: unknown = {}) {
    busy = true;
    say("");
    try {
      const r = await api("POST", path, body);
      if (r.status === 200) return r.data;
      say(t("problem", r.data.error || r.status), true);
    } catch { /* banner shown */ } finally {
      busy = false;
    }
  }
  async function list() {
    const r = await api("GET", "/api/profiles").catch(() => null);
    if (r?.status === 200) profiles = r.data.profiles;
  }
  async function change(what: "switch" | "add" | "rename" | "delete", body: object) {
    const d = await ask("/api/profiles/" + what, body);
    if (!d) return;
    profiles = d.profiles;
    renaming = deleting = null;
    newName = "";
    if (what !== "delete") await store.load().catch(() => {});
  }
  async function takeOver() {
    const d = await ask("/api/profile/import");
    if (!d) return;
    say(t("importOk", d.pages, d.keys, d.icons) + (d.missing.length ? " " + t("importMissing", d.missing.join(", ")) : ""));
    await list();
    await store.load().catch(() => {});
  }
  async function bugReport() {
    const d = await ask("/api/bugreport");
    if (d) say(t("bugreportOk", d.file));
  }
  async function pick(l: Language) {
    if (await ask("/api/language", { language: l })) setLanguage(l);
  }
  async function refresh() {
    const r = await api("GET", "/api/status").catch(() => null);
    if (r?.status === 200) [autostart, detailed] = [r.data.autostart, r.data.detailed_log];
  }
  async function toggle(path: string, body: object) {
    await ask(path, body);
    await refresh();
  }
  onMount(() => {
    list();
    refresh();
  });
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && (ui.settings = false)} />

<div class="veil">
  <div class="dialog prefs" role="dialog" aria-modal="true" aria-labelledby="settings-title">
    <div class="row"><h2 id="settings-title">{t("settings")}</h2><button type="button" class="secondary" id="settings-close" onclick={() => (ui.settings = false)}>{t("close")}</button></div>

    <div class="field">
      <label for="language">{t("language")}</label>
      <select id="language" value={language()} onchange={(e) => pick(e.currentTarget.value as Language)}>
        <option value="de">Deutsch</option>
        <option value="en">English</option>
      </select>
    </div>

    <h3>{t("profiles")}</h3>
    {#if store.dirty}<p class="hint">{t("profileDirty")}</p>{/if}
    {#if !profiles.some((p) => p.id === "")}<p class="hint">{t("profilesNone")}</p>{/if}
    <!-- The list picks the profile to manage; the one in use is marked and cannot be deleted. -->
    {#if chosen}
      <div class="field">
        <label for="profile-select">{t("profiles")}</label>
        <select id="profile-select" value={chosen.id} onchange={(e) => (selected = e.currentTarget.value)}>
          {#each rows as p (p.id)}<option value={p.id}>{p.name}{p.id === active?.id ? " ✓" : ""}</option>{/each}
        </select>
      </div>
      <div class="row" data-profile={chosen.id}>
        {#if renaming === chosen.id}
          <input type="text" id="profile-renamed" aria-label={t("profileName")} maxlength="60" bind:value={renamed} />
          <button type="button" id="profile-rename-yes" disabled={locked || !renamed.trim()} onclick={() => change("rename", { id: chosen.id, name: renamed })}>{t("save")}</button>
          <button type="button" class="secondary" onclick={() => (renaming = null)}>{t("importNo")}</button>
        {:else if deleting === chosen.id}
          <span>{t("profileDeleteAsk", chosen.name)}</span>
          <button type="button" class="danger" id="profile-delete-yes" disabled={locked} onclick={() => change("delete", { id: chosen.id })}>{t("delete")}</button>
          <button type="button" class="secondary" onclick={() => (deleting = null)}>{t("importNo")}</button>
        {:else}
          {#if chosen.id !== active?.id}<button type="button" class="use" disabled={locked} onclick={() => change("switch", { id: chosen.id })}>{t("profileUse")}</button>{/if}
          <button type="button" class="secondary rename" disabled={locked} onclick={() => ((renaming = chosen.id), (renamed = chosen.name))}>{t("profileRename")}</button>
          {#if chosen.id !== active?.id}<button type="button" class="secondary delete" disabled={locked} onclick={() => (deleting = chosen.id)}>{t("delete")}</button>{/if}
        {/if}
      </div>
    {/if}
    {#if profiles.some((p) => p.id === "")}
      <div class="row">
        <input type="text" id="profile-new" aria-label={t("profileNew")} placeholder={t("profileNew")} maxlength="60" bind:value={newName} />
        <button type="button" class="secondary" id="profile-add" disabled={locked || !newName.trim()} onclick={() => change("add", { name: newName })}>{t("profileCreate")}</button>
      </div>
    {/if}
    <div class="row"><button type="button" class="secondary" id="settings-import" disabled={locked} onclick={takeOver}>{t("importGo")} (Ulanzi)</button></div>

    {#if store.doc}
      <h3>{t("device")}</h3>
      <DeviceBar {store} />
      <p class="hint">{t("deviceHint")}</p>
    {/if}

    <h3>{t("autostart")}</h3>
    <label class="switch"><input type="checkbox" id="settings-autostart" role="switch" checked={autostart} onchange={(e) => toggle("/api/autostart", { on: e.currentTarget.checked })}> <span>{t("autostartBox")}</span></label>

    <h3>{t("help")}</h3>
    <label class="switch"><input type="checkbox" id="settings-detailed" role="switch" checked={detailed} onchange={(e) => toggle("/api/log", { detailed: e.currentTarget.checked })}> <span>{t("detailed")}</span></label>
    <div class="row">
      <button type="button" class="secondary" id="settings-log" onclick={() => ask("/api/log/open")}>{t("logOpen")}</button>
      <button type="button" class="secondary" id="settings-bugreport" disabled={busy} onclick={bugReport}>{t("bugreport")}</button>
    </div>
    <p class="st" class:bad id="settings-st" role="status">{text}</p>

    <h3>{t("about")}</h3>
    <a class="kofi" id="settings-kofi" href="https://ko-fi.com/painterino" target="_blank" rel="noreferrer">♥ {t("supportKofi")}</a>
    <p class="hint">© 2026 PainterinoGit · MIT OR Apache-2.0<br><a id="settings-repo" href="https://github.com/PainterinoGit/ulanzi-deckd" target="_blank" rel="noreferrer">github.com/PainterinoGit/ulanzi-deckd</a></p>
  </div>
</div>
