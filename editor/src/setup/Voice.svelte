<script lang="ts">
  // The voice changer: virtual cable, microphone, switch and the deck pages. Looks again with every status of the
  // setup page, so it moves on by itself once the cable is there.
  import { untrack } from "svelte";
  import { api } from "../lib/api.svelte";
  import { addVoicePages } from "../lib/doc";
  import { t } from "../lib/i18n";
  import Step from "./Step.svelte";

  // `unsaved`: the pages are written to the profile; open changes in the keys view would collide.
  // `beat`: the setup page's last status; no own timer, so a service that is gone is asked only once per round.
  let { unsaved, beat }: { unsaved: boolean; beat: unknown } = $props();
  type View = {
    enabled: boolean; microphone: string; default_microphone: string; microphones: { value: string; label: string }[];
    cable: boolean; available: boolean; monitor: boolean; active: string | null; mods: { id: string; name: string }[];
  };
  let v = $state.raw<View | null>(null);
  let problem = $state(""), pages = $state(""), busy = $state(false);

  const chosen = $derived.by(() => {
    const known = (id: string) => v?.microphones.some((m) => m.value === id);
    return v ? [v.microphone, v.default_microphone].find(known) ?? "" : "";
  });

  async function look() {
    const r = await api("GET", "/api/voice");
    if (r.status === 200) v = r.data;
  }
  async function send(path: string, body: unknown) {
    busy = true;
    try {
      const r = await api("POST", path, body);
      problem = r.status === 200 ? "" : r.data.error || String(r.status);
      await look();
    } catch { /* the banner says the service is gone */ }
    busy = false;
  }
  async function createPages() {
    busy = true;
    try {
      const r = (await api("GET", "/api/editor/profile")).data;
      if (r.source !== "own" || !r.doc) pages = t("voicePagesOwn");
      else {
        const next = addVoicePages(r.doc);
        if (!next) pages = t("voicePagesNo");
        else {
          const w = await api("PUT", "/api/editor/profile", { rev: r.rev, doc: next });
          pages = w.status === 200 ? t("voicePagesDone") : t("problem", w.data.error || w.status);
        }
      }
    } catch { /* banner shown */ }
    busy = false;
  }
  $effect(() => {
    void beat;
    untrack(() => void look().catch(() => {}));
  });
</script>

<Step id="s-voice" n="♪" extra>
  <h2>{t("voice")}</h2>
  {#if v && !v.cable}
    <p class="hint">{t("voiceCableWhat")}</p>
    <p class="hint">VB-Audio, <a id="voice-download" href="https://www.vb-cable.com" target="_blank" rel="noreferrer">www.vb-cable.com</a>. VB-CABLE is a donationware, all participations are welcome. {t("voiceCablePaid")}</p>
    <ol class="hint" id="voice-steps"><li>{t("voiceStep1")}</li><li>{t("voiceStep2")}</li><li>{t("voiceStep3")}</li></ol>
    <p class="hint">{t("voiceStepsAfter")}</p>
  {:else if v}
    <p class="st">{t("voiceCableOk")}</p>
  {/if}
  <div class="field"><label for="voice-mic">{t("voiceMic")}</label>
    <select id="voice-mic" value={chosen} disabled={busy} onchange={(e) => send("/api/voice", { microphone: e.currentTarget.value })}>
      {#if !chosen}<option value="">{t("notSet")}</option>{/if}
      {#each v?.microphones ?? [] as m (m.value)}<option value={m.value}>{m.label}</option>{/each}
    </select></div>
  <label class="switch"><input type="checkbox" id="voice-on" role="switch" checked={v?.enabled ?? false} disabled={busy || !v || (!v.enabled && (!v.cable || !chosen))}
    onchange={(e) => send("/api/voice", e.currentTarget.checked ? { enabled: true, microphone: chosen } : { enabled: false })}> <span>{t("voiceOn")}</span></label>
  {#if v?.enabled && !v.available}<p class="st bad" id="voice-gone" role="status">{t("voiceGone")}</p>{/if}
  <label class="switch"><input type="checkbox" id="voice-monitor" role="switch" checked={v?.monitor ?? false} disabled={busy || !v?.enabled || !v.available}
    onchange={(e) => send("/api/voice/monitor", { on: e.currentTarget.checked })}> <span>{t("voiceMonitor")}</span></label>
  <p class="hint">{t("voiceMonitorHint")}</p>
  <div class="row" id="voice-mods" role="group" aria-label={t("voiceTry")}>
    {#each v?.mods ?? [] as m (m.id)}
      <button type="button" class="secondary" id="voice-mod-{m.id}" aria-pressed={v?.active === m.id} disabled={busy || !v?.enabled || !v.available}
        onclick={() => send("/api/voice/mod", { mod: v?.active === m.id ? null : m.id })}>{m.name}</button>
    {/each}
  </div>
  <p class="hint">{t("voiceTryHint")}</p>
  <p class="hint">{t("voiceStandard")}</p>
  <p class="hint">{t("voiceWithout")}</p>
  <div class="row"><button type="button" class="secondary" id="voice-page" disabled={busy || unsaved} onclick={createPages}>{t("voicePages")}</button></div>
  {#if unsaved}<p class="hint">{t("saveFirstDone")}</p>{/if}
  <p class="st" id="voice-page-st" role="status">{pages}</p>
  <p class="st" class:bad={!!problem} id="voice-st" role="status">{problem ? t("problem", problem) : ""}</p>
</Step>
