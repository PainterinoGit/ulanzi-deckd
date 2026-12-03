<script lang="ts">
  import { onMount } from "svelte";
  import { api, session } from "../lib/api.svelte";
  import { t } from "../lib/i18n";
  import Status from "../lib/Status.svelte";
  import type { Store } from "../lib/store.svelte";
  import Device from "./Device.svelte";
  import type { Drafts } from "./drafts";
  import Step from "./Step.svelte";
  import Update from "./Update.svelte";

  type Cls = "" | "ok" | "wait" | "bad";
  type Line = { cls: Cls; text: string };
  const none: Line = { cls: "", text: "" };
  const line = (cls: Cls, text: string): Line => ({ cls, text });

  let s = $state<any>(null);
  let autostart = $state(false), autostartBusy = false;
  let detailed = $state(false), detailedBusy = false;
  // `unsaved`: changes in the keys view would be lost by the restart that "Done" brings.
  let { drafts, store }: { drafts: Drafts; store: Store } = $props();
  const unsaved = $derived(!!store.doc && store.dirty);
  let clocks = $state<string[]>([]);
  let secret = $state("");
  // Already connected: the instructions fold away behind "Log in again" (opened stays open).
  let opened = $state({ discord: false, twitch: false });
  let busy = $state({ discord: false, twitch: false, quit: false, report: false, import: false, done: false });
  let discordLogin = $state<Line>(none), twitchLogin = $state<Line>(none);
  let importSt = $state<Line>(none), asking = $state(false);
  let reportText = $state(""), doneSt = $state<Line>(none), finished = $state(false);
  let copied = $state(false);

  const st = $derived(s?.status);
  const prof = $derived(s?.profile);
  const hasProfile = $derived(!!(prof || st?.profile));
  const own = $derived(st?.profile_source === "own");
  const ownBroken = $derived(own && !st?.profile);
  const gone = $derived(!!(st?.profile && !st?.profile_source));

  const ulanzi = $derived.by<Line>(() => {
    if (!st) return none;
    if (st.ulanzi_running) return line("wait", t("ulanziRunning"));
    if (ownBroken) return line("bad", t("ownBroken"));
    if (gone) return line("bad", t("profileGone", st.profile));
    if (hasProfile) return line("ok", t(own ? "ownOk" : "profileOk", st.profile || "", st.pages));
    return line("bad", t("profileNone"));
  });
  const part = (p: any, ok: string, off: string): Line =>
    p.state === "ok" ? line("ok", ok) : p.state === "problem" ? line("bad", t("problem", p.text)) : line("", off);
  const stateOf = (p: any) => (p?.state === "ok" ? "ok" : p?.state === "problem" ? "bad" : "todo");
  const deck = $derived.by<Line>(() => {
    if (!st) return none;
    if (st.ulanzi_running) return line("wait", t("deckWait"));
    return part(st.deck, t("deckOk") + (st.firmware ? " Firmware " + st.firmware : ""), t("deckOff"));
  });

  const show = $derived({ obs: !!(prof && prof.obs_keys > 0), discord: !!(prof && prof.discord_keys > 0), twitch: !!(prof && prof.clip_key) });
  const states = $derived({
    ulanzi: !st ? "todo" : st.ulanzi_running ? "wait" : hasProfile && !ownBroken && !gone ? "ok" : "bad",
    deck: !st ? "todo" : st.ulanzi_running ? "wait" : stateOf(st.deck),
    auto: s?.autostart ? "ok" : "todo",
    obs: stateOf(st?.obs),
    discord: drafts.discordLoggedIn ? "ok" : stateOf(st?.discord),
    twitch: stateOf(st?.twitch),
    clock: st ? "ok" : "todo",
  });
  const counted = $derived([states.ulanzi, states.deck, states.auto, states.clock,
    ...(show.obs ? [states.obs] : []), ...(show.discord ? [states.discord] : []), ...(show.twitch ? [states.twitch] : [])]);
  const ready = $derived(counted.filter((x) => x === "ok").length);

  let first = true;
  async function refresh() {
    if (session.expired || finished) return;
    let v: any;
    try { v = (await api("GET", "/api/status")).data; } catch { return; }
    if (!v?.status) return;
    s = v;
    // The device settings are part of the profile: loaded here too, and watched for changes made elsewhere.
    // Only after the status answered, so a gone service still counts one failure per look.
    (store.source === undefined ? store.load() : store.check()).catch(() => {});
    if (!autostartBusy) autostart = v.autostart;
    if (!detailedBusy) detailed = v.detailed_log;
    if (first) {
      first = false;
      drafts.twitchId ??= v.config.twitch_client_id || "";
      const folders: string[] = v.profile?.folders || [];
      clocks = folders.length ? folders : [v.config.clock_folder];
      drafts.clock ??= v.config.clock_folder;
      if (!doneSt.text) doneSt = line("", t("doneHint"));
    }
  }
  onMount(() => {
    refresh();
    const timer = setInterval(refresh, 2000);
    return () => clearInterval(timer);
  });

  async function pollLogin(path: string, put: (l: Line) => void, after?: () => Promise<void>) {
    for (;;) {
      let v: any;
      try { v = (await api("GET", path)).data; } catch { return; }
      if (v.state === "waiting") put(line("wait", v.text || t("loginWait")));
      else if (v.state === "done") { put(line("ok", t("loggedIn", v.text))); await after?.(); return; }
      else { put(line("bad", v.text || t("problem", v.state))); return; }
      await new Promise((r) => setTimeout(r, 1000));
    }
  }
  async function loadDevices() {
    drafts.discordLoggedIn = true;
    drafts.devices = (await api("GET", "/api/discord/devices")).data;
  }
  async function loginDiscord() {
    const body = { client_id: drafts.discordId.trim(), secret: secret.trim() };
    secret = "";
    busy.discord = true;
    discordLogin = line("wait", t("loginWait"));
    try {
      await api("POST", "/api/discord/login", body);
      await pollLogin("/api/discord/login", (l) => (discordLogin = l), loadDevices);
    } catch { /* banner shown */ }
    busy.discord = false;
  }
  async function loginTwitch() {
    busy.twitch = true;
    twitchLogin = line("wait", t("loginWait"));
    try {
      await api("POST", "/api/twitch/login", { client_id: (drafts.twitchId ?? "").trim() });
      await pollLogin("/api/twitch/login", (l) => (twitchLogin = l));
    } catch { /* banner shown */ }
    busy.twitch = false;
  }
  async function quitUlanzi() {
    busy.quit = true;
    await api("POST", "/api/ulanzi/quit", {}).catch(() => {});
    busy.quit = false;
    refresh();
  }
  async function takeOver(replace: boolean) {
    asking = false;
    busy.import = true;
    importSt = line("wait", t("importRun"));
    try {
      const r = await api("POST", "/api/profile/import", { replace });
      const d = r.data;
      if (r.status === 409) { importSt = none; asking = true; }
      else if (r.status !== 200) importSt = line("bad", t("problem", d.error || r.status));
      else importSt = line("ok", t("importOk", d.pages, d.keys, d.icons) + (d.missing.length ? " " + t("importMissing", d.missing.join(", ")) : ""));
    } catch (err: any) {
      importSt = line("bad", t("problem", err.message || err));
    }
    busy.import = false;
    refresh();
  }
  async function bugReport() {
    busy.report = true;
    reportText = "";
    try {
      const r = await api("POST", "/api/bugreport", {});
      reportText = r.status === 200 ? t("bugreportOk", r.data.file) : t("problem", r.data.error || r.status);
    } catch (err: any) {
      reportText = t("problem", err.message || err);
    }
    busy.report = false;
  }
  async function setDetailed(on: boolean) {
    detailed = on;
    detailedBusy = true;
    await api("POST", "/api/log", { detailed: on }).catch(() => {});
    detailedBusy = false;
    refresh();
  }
  async function setAutostart(on: boolean) {
    autostart = on;
    autostartBusy = true;
    await api("POST", "/api/autostart", { on }).catch(() => {});
    autostartBusy = false;
    refresh();
  }
  async function done() {
    if (unsaved) {
      doneSt = line("bad", t("saveFirstDone"));
      return;
    }
    busy.done = true;
    const body: Record<string, unknown> = { clock_folder: drafts.clock };
    if (drafts.devices.length) body.discord_output_devices = drafts.devices.filter((d) => d.selected).map((d) => d.name);
    if (drafts.twitchId?.trim()) body.twitch_client_id = drafts.twitchId.trim();
    try {
      const r = await api("POST", "/api/done", body);
      if (r.status === 200) { finished = true; doneSt = line("ok", t("doneOk")); return; }
      doneSt = line("bad", t("problem", r.data.error || r.status));
    } catch { /* banner shown */ }
    busy.done = false;
  }
  async function copy() {
    try {
      await navigator.clipboard.writeText("http://localhost:30910");
      copied = true;
    } catch { /* clipboard blocked: the address stays visible to copy by hand */ }
    setTimeout(() => (copied = false), 1500);
  }
</script>

<fieldset class="plain" disabled={session.expired || finished}>
<main>
  <header>
    <svg class="logo" viewBox="0 0 48 48" aria-hidden="true">
      <rect x="3" y="9" width="42" height="30" rx="7" fill="#1b2336" stroke="#475569" stroke-width="1.5"/>
      <rect x="9" y="15" width="8" height="8" rx="2" fill="#22c55e"/><rect x="20" y="15" width="8" height="8" rx="2" fill="#22c55e"/>
      <rect x="31" y="15" width="8" height="8" rx="2" fill="#334155"/><rect x="9" y="26" width="8" height="8" rx="2" fill="#334155"/>
      <rect x="20" y="26" width="8" height="8" rx="2" fill="#22c55e"/><rect x="31" y="26" width="8" height="8" rx="2" fill="#334155"/>
    </svg>
    <div>
      <h1>deckd <span>{t("title")}</span></h1>
      <p class="intro">{t("intro")}</p>
    </div>
  </header>

  <div class="progress" aria-hidden="true">
    <div class="progress-row"><span>{t("progress")}</span><span id="progress-text">{t("progressOf", ready, counted.length)}</span></div>
    <div class="bar"><div style:width="{Math.round((100 * ready) / Math.max(1, counted.length))}%"></div></div>
  </div>

  <Step id="s-ulanzi" n="1" state={states.ulanzi}>
    <h2>{t("ulanzi")}</h2>
    <Status id="ulanzi-st" {...ulanzi} />
    {#if st && !hasProfile}
      <p class="hint">{t("ulanziHelp")} <a href="https://www.ulanzi.com" target="_blank" rel="noopener">ulanzi.com</a></p>
    {/if}
    {#if st?.ulanzi_running}
      <button class="secondary" id="quit-ulanzi" disabled={busy.quit} onclick={quitUlanzi}>{t("quitUlanzi")}</button>
    {/if}
    {#if st?.profile_source}
      <div id="import">
        <p class="hint">{t(own ? "importAgainHint" : "importHint")}</p>
        <div class="row"><button class="secondary" id="import-go" disabled={busy.import} onclick={() => (own ? (asking = true) : takeOver(false))}>{t(own ? "importAgain" : "importGo")}</button></div>
        {#if asking}
          <div id="import-confirm">
            <p class="hint">{t("importConfirm")}</p>
            <div class="row"><button id="import-yes" onclick={() => takeOver(true)}>{t("importYes")}</button><button class="secondary" id="import-no" onclick={() => (asking = false)}>{t("importNo")}</button></div>
          </div>
        {/if}
        <Status id="import-st" {...importSt} />
      </div>
    {/if}
  </Step>

  <Step id="s-deck" n="2" state={states.deck}>
    <h2>{t("deck")}</h2>
    <Status id="deck-st" {...deck} />
  </Step>

  <Step id="s-auto" n="3" state={states.auto}>
    <h2><span>{t("autostart")}</span><span class="tag">{t("recommended")}</span></h2>
    <label class="switch"><input type="checkbox" id="autostart" role="switch" checked={autostart} onchange={(e) => setAutostart(e.currentTarget.checked)}> <span>{t("autostartBox")}</span></label>
    <p class="hint">{t("autostartHint")}</p>
  </Step>

  <Step id="s-obs" n="4" state={states.obs} hidden={!show.obs}>
    <h2>OBS</h2>
    <Status id="obs-st" {...(st ? part(st.obs, t("obsOk"), t("obsOff")) : none)} />
  </Step>

  <Step id="s-discord" n="5" state={states.discord} hidden={!show.discord}>
    <h2>Discord</h2>
    <Status id="discord-st" {...(st ? part(st.discord, t("discordOk"), t("discordOff")) : none)} />
    {#if st?.discord.state === "ok" && !opened.discord}
      <button class="secondary" id="d-again" onclick={() => (opened.discord = true)}>{t("again")}</button>
    {/if}
    <div id="discord-form" hidden={st?.discord.state === "ok" && !opened.discord}>
      <p class="hint">{t("discordWhy")}</p>
      <ol class="howto">
        <li><span>{t("d1")}</span> <a href="https://discord.com/developers/applications" target="_blank" rel="noopener">discord.com/developers/applications</a></li>
        <li>{t("d2")}</li>
        <li><span>{t("d3")}</span> <code>http://localhost:30910</code> <button class="copy" type="button" onclick={copy}>{t(copied ? "copied" : "copy")}</button></li>
        <li>{t("d4")}</li>
        <li>{t("d5")}</li>
      </ol>
      <div class="field"><label for="d-id">Client ID</label><input type="text" id="d-id" autocomplete="off" spellcheck="false" inputmode="numeric" bind:value={drafts.discordId}></div>
      <div class="field"><label for="d-secret">Client Secret</label><input type="password" id="d-secret" autocomplete="off" spellcheck="false" bind:value={secret}></div>
      <div class="row"><button id="d-login" disabled={busy.discord} onclick={loginDiscord}>{t("login")}</button></div>
      <Status id="d-login-st" {...discordLogin} />
    </div>
    {#if drafts.devices.length}
      <div id="d-devices">
        <p class="hint">{t("devices")}</p>
        <div class="devices">
          {#each drafts.devices as d}<label class="device"><input type="checkbox" bind:checked={d.selected}>{d.name}</label>{/each}
        </div>
      </div>
    {/if}
  </Step>

  <Step id="s-twitch" n="6" state={states.twitch} hidden={!show.twitch}>
    <h2><span>{t("twitch")}</span><span class="tag">{t("optional")}</span></h2>
    <Status id="twitch-st" {...(st ? part(st.twitch, t("twitchOk"), t("twitchOff")) : none)} />
    {#if st?.twitch.state === "ok" && !opened.twitch}
      <button class="secondary" id="t-again" onclick={() => (opened.twitch = true)}>{t("again")}</button>
    {/if}
    <div id="twitch-form" hidden={st?.twitch.state === "ok" && !opened.twitch}>
      <ol class="howto">
        <li><span>{t("t1")}</span> <a href="https://dev.twitch.tv/console/apps" target="_blank" rel="noopener">dev.twitch.tv/console/apps</a></li>
        <li>{t("t2")}</li>
      </ol>
      <div class="field"><label for="t-id">Client ID</label><input type="text" id="t-id" autocomplete="off" spellcheck="false" bind:value={drafts.twitchId}></div>
      <div class="row"><button id="t-login" disabled={busy.twitch} onclick={loginTwitch}>{t("login")}</button></div>
    </div>
    <Status id="t-login-st" {...twitchLogin} />
  </Step>

  <Step id="s-clock" n="7" state={states.clock}>
    <h2>{t("clock")}</h2>
    <div class="field"><label for="clock">{t("clockLabel")}</label>
      <select id="clock" bind:value={drafts.clock}>{#each clocks as c}<option value={c}>{c}</option>{/each}</select></div>
  </Step>

  {#if store.doc}<Device {store} />{/if}

  <Update {unsaved} />

  <Step id="s-help" n="?" extra>
    <h2>{t("help")}</h2>
    <label class="switch"><input type="checkbox" id="detailed" role="switch" checked={detailed} onchange={(e) => setDetailed(e.currentTarget.checked)}> <span>{t("detailed")}</span></label>
    <p class="hint">{t("detailedHint")}</p>
    <div class="row"><button class="secondary" id="bugreport" disabled={busy.report} onclick={bugReport}>{t("bugreport")}</button></div>
    <p class="hint">{t("bugreportHint")}</p>
    <p class="st" id="bugreport-st" role="status">{reportText}</p>
  </Step>
</main>

<div class="finish">
  <div class="finish-in">
    <Status id="done-st" {...doneSt} />
    <button id="done" disabled={busy.done || session.expired || finished} onclick={done}>{t("done")}</button>
  </div>
</div>
</fieldset>
