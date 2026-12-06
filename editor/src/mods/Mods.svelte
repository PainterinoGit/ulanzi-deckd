<script lang="ts">
  // Own voice mods: a chain of blocks with sliders, tried with the voice changer, put on a key.
  import { onMount } from "svelte";
  import { api, session } from "../lib/api.svelte";
  import { addModKey } from "../lib/doc";
  import { t } from "../lib/i18n";
  import BlockRow from "./BlockRow.svelte";
  import { BLOCKS, newBlock } from "./blocks";

  type Mod = { id?: string; name: string; blocks: Record<string, any>[] };
  let { unsaved }: { unsaved: boolean } = $props();
  let draft = $state<Mod[]>([]);
  let saved = $state("[]");
  let templates = $state.raw<Mod[]>([]);
  let skipped = $state.raw<string[]>([]);
  let limits = $state({ mods: 32, blocks: 6, name: 30 });
  let at = $state(0);
  let ready = $state(false), active = $state<string | null>(null);
  let busy = $state(false);
  let st = $state({ bad: false, text: "" });

  const dirty = $derived(JSON.stringify(draft) !== saved);
  const mod = $derived(draft[at]);
  const known = $derived(!dirty && !!mod?.id);

  function take(data: any) {
    draft = structuredClone(data.mods ?? []);
    saved = JSON.stringify(draft);
    templates = data.templates ?? [];
    skipped = data.skipped ?? [];
    limits = data.limits ?? limits;
    at = Math.min(at, draft.length - 1);
  }
  async function look() {
    const r = await api("GET", "/api/voice");
    if (r.status === 200) [ready, active] = [!!(r.data.enabled && r.data.available), r.data.active ?? null];
  }
  onMount(() => {
    api("GET", "/api/mods").then((r) => r.status === 200 && take(r.data)).catch(() => {});
    const again = () => !session.expired && look().catch(() => {});
    again();
    const timer = setInterval(again, 2000);
    return () => clearInterval(timer);
  });

  async function run(job: () => Promise<void>) {
    busy = true;
    try {
      await job();
    } catch { /* the banner says the service is gone */ }
    busy = false;
  }
  function say(text: string, bad = false) {
    st = { bad, text };
  }
  const add = (m: Mod) => {
    if (draft.length >= limits.mods) return say(t("modsFull", limits.mods), true);
    draft.push(m);
    at = draft.length - 1;
    say("");
  };
  const fresh = () => add({ name: t("modNew"), blocks: [] });
  function fromTemplate(id: string) {
    const tpl = templates.find((x) => x.id === id);
    if (tpl) add({ name: tpl.name, blocks: structuredClone(tpl.blocks) });
  }
  const copy = () => mod && add({ name: `${mod.name} ${t("modCopy")}`.slice(0, limits.name), blocks: structuredClone($state.snapshot(mod.blocks)) });
  function remove() {
    draft.splice(at, 1);
    at = Math.max(0, Math.min(at, draft.length - 1));
  }
  const patch = (i: number, p: Record<string, unknown>) => (mod.blocks[i] = { ...mod.blocks[i], ...p });
  function move(i: number, by: number) {
    const [b] = mod.blocks.splice(i, 1);
    mod.blocks.splice(i + by, 0, b);
  }

  const save = () => run(async () => {
    const r = await api("PUT", "/api/mods", { mods: $state.snapshot(draft) });
    if (r.status !== 200) return say(t("problem", r.data.error || r.status), true);
    take(r.data);
    say(t("modSaved"));
  });
  const tryIt = () => run(async () => {
    const r = await api("POST", "/api/voice/mod", { mod: active === mod.id ? null : mod.id });
    if (r.status !== 200) say(t("problem", r.data.error || r.status), true);
    await look();
  });
  const makeKey = () => run(async () => {
    const r = (await api("GET", "/api/editor/profile")).data;
    if (r.source !== "own" || !r.doc) return say(t("voicePagesOwn"), true);
    const next = addModKey(r.doc, mod.id!, mod.name);
    if (!next) return say(t("modNoKey"), true);
    const w = await api("PUT", "/api/editor/profile", { rev: r.rev, doc: next });
    if (w.status === 200) say(t("modKeyDone"));
    else say(t("problem", w.data.error || w.status), true);
  });
</script>

<div class="scroll">
  <main class="mods">
    <h1>{t("modsTitle")}</h1>
    <p class="intro">{t("modsGuide")}</p>
    {#if skipped.length}
      <div class="panel" id="mods-skipped" role="status">{#each skipped as line}<p class="st bad">{line}</p>{/each}</div>
    {/if}
    <div class="cols">
      <section class="panel" aria-label={t("modsTitle")}>
        <ul id="mod-list">
          {#each draft as m, i (i)}
            <li><button type="button" class="item mod-item" class:current={i === at} aria-current={i === at ? "true" : undefined} onclick={() => (at = i)}>{m.name}</button></li>
          {:else}
            <li class="hint">{t("modNone")}</li>
          {/each}
        </ul>
        <div class="row">
          <button type="button" class="secondary" id="mod-new" disabled={busy || draft.length >= limits.mods} onclick={fresh}>{t("modNewButton")}</button>
          <select id="mod-template" aria-label={t("modFromTemplate")} disabled={busy || draft.length >= limits.mods} value="" onchange={(e) => { fromTemplate(e.currentTarget.value); e.currentTarget.value = ""; }}>
            <option value="">{t("modFromTemplate")}</option>
            {#each templates as tpl (tpl.id)}<option value={tpl.id}>{tpl.name}</option>{/each}
          </select>
        </div>
      </section>

      {#if mod}
        <section class="panel" aria-label={mod.name}>
          <div class="field"><label for="mod-name">{t("modName")}</label>
            <input type="text" id="mod-name" maxlength={limits.name} bind:value={mod.name} /></div>
          <ol class="blocks">
            {#each mod.blocks as b, i (i)}
              <BlockRow block={b} index={i} first={i === 0} last={i === mod.blocks.length - 1} onchange={(p) => patch(i, p)} onremove={() => mod.blocks.splice(i, 1)} onmove={(by) => move(i, by)} />
            {/each}
          </ol>
          <div class="field"><label for="block-add">{t("blockAdd")}</label>
            <select id="block-add" value="" disabled={mod.blocks.length >= limits.blocks} onchange={(e) => { mod.blocks.push(newBlock(e.currentTarget.value) as any); e.currentTarget.value = ""; }}>
              <option value="">{mod.blocks.length >= limits.blocks ? t("blocksFull", limits.blocks) : t("blockAddChoose")}</option>
              {#each Object.entries(BLOCKS) as [type, k] (type)}<option value={type}>{k.label}</option>{/each}
            </select></div>
          <div class="row">
            <button type="button" id="mod-save" disabled={busy || !dirty || !mod.name.trim()} onclick={save}>{t("save")}</button>
            <button type="button" class="secondary" id="mod-try" aria-pressed={active === mod.id} disabled={busy || !known || !ready} onclick={tryIt}>{t("modTry")}</button>
            <button type="button" class="secondary" id="mod-key" disabled={busy || !known || unsaved} onclick={makeKey}>{t("modKey")}</button>
            <button type="button" class="secondary" id="mod-copy" disabled={busy} onclick={copy}>{t("modCopyButton")}</button>
            <button type="button" class="secondary" id="mod-delete" disabled={busy} onclick={remove}>{t("delete")}</button>
          </div>
          {#if !known}<p class="hint">{t("modSaveFirst")}</p>{:else if !ready}<p class="hint">{t("modNotReady")}</p>{:else}<p class="hint">{t("voiceTryHint")}</p>{/if}
          {#if unsaved}<p class="hint">{t("saveFirstDone")}</p>{/if}
        </section>
      {/if}
    </div>
    <p class="st" class:bad={st.bad} id="mods-st" role="status">{st.text}</p>
  </main>
</div>

<style>
  .mods { padding: var(--s4, 20px); max-width: 1000px; margin: 0 auto; display: grid; gap: var(--s3, 12px); }
  .cols { display: grid; grid-template-columns: minmax(180px, 260px) 1fr; gap: var(--s4, 20px); align-items: start; }
  .blocks { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--s3, 12px); }
  :global(.block) { border: 1px solid var(--line-strong, #3f3f46); border-radius: 8px; padding: var(--s3, 12px); }
  :global(.block .head) { display: flex; justify-content: space-between; align-items: center; }
  :global(.block button.small) { min-height: 32px; padding: 2px 10px; }
  .current { outline: 2px solid var(--accent, #22c55e); }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 2px; }
</style>
