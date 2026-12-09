<script lang="ts">
  // A picture for the deck itself: cut to its size here, kept in the profile.
  import { api } from "../lib/api.svelte";
  import { t } from "../lib/i18n";
  import { icons, want } from "../lib/icons.svelte";
  import type { Store } from "../lib/store.svelte";
  import { cover } from "./resize";
  import { render, themes } from "./themes";

  let { store, kind }: { store: Store; kind: "standby" | "background" } = $props();
  // The sizes Ulanzi Studio uploads.
  const specs = {
    standby: { key: "standby_picture", w: 1220, h: 708, type: "image/jpeg", label: "standbyPicture", hint: "standbyPictureHint" },
    background: { key: "clock_background", w: 458, h: 196, type: "image/png", label: "displayPicture", hint: "backgroundHint" },
  } as const;
  const spec = $derived(specs[kind]);
  const used = $derived(store.doc?.[spec.key] ?? "");
  $effect(() => void want([used]));
  let error = $state("");
  const raw = (file: File) => new Promise<string>((done, fail) => {
    const r = new FileReader();
    r.onload = () => done(String(r.result));
    r.onerror = () => fail(r.error);
    r.readAsDataURL(file);
  });

  // A drawn theme goes the same way as a chosen file: cut here, stored by the service.
  async function theme(id: string) {
    error = "";
    try {
      const data = render(themes.find((x) => x.id === id)!, spec.w, spec.h, spec.type);
      const r = await api("POST", "/api/editor/screen-picture", { kind, data });
      if (r.status === 200) store.change({ ...store.doc!, [spec.key]: r.data.icon });
      else error = t("problem", r.data.error || r.status);
    } catch (e: any) {
      error = t("problem", e.message || String(e));
    }
  }

  async function choose(input: HTMLInputElement) {
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    error = "";
    try {
      // An animation is kept as it is: deckd plays it frame by frame.
      const moving = kind === "background" && /^image\/(gif|webp)$/.test(file.type);
      const data = moving ? await raw(file) : await cover(file, spec.w, spec.h, spec.type);
      const r = await api("POST", "/api/editor/screen-picture", { kind, data });
      if (r.status === 200) store.change({ ...store.doc!, [spec.key]: r.data.icon });
      else error = t("problem", r.data.error || r.status);
    } catch (e: any) {
      error = t("problem", e.message || String(e));
    }
  }
</script>

{#snippet keys()}
  <!-- The deck's 5 x 3 keys over the picture; the wide display takes the last two of the bottom row. -->
  <div class="deckkeys" aria-hidden="true">
    {#each Array(15) as _, i}{#if i !== 14}<i class:wide={i === 13}></i>{/if}{/each}
  </div>
{/snippet}

<div class="field screen">
  <label for="{kind}-file">{t(spec.label)}</label>
  {#if kind === "standby"}
    <div class="themes" role="group" aria-label={t("themes")}>
      {#each themes as th}
        <button type="button" class="theme" onclick={() => theme(th.id)}>
          <span class="shot"><img src={render(th, 244, 142)} alt="" />{@render keys()}</span>
          <span>{t("theme_" + th.id)}</span>
        </button>
      {/each}
    </div>
  {/if}
  {#if used && icons[used]}
    <div class="shot"><img src={icons[used]} alt="" />
      {#if kind === "standby"}{@render keys()}{/if}
    </div>
  {/if}
  <input type="file" id="{kind}-file" accept={kind === "background" ? "image/png,image/jpeg,image/gif,image/webp" : "image/png,image/jpeg"} onchange={(e) => choose(e.currentTarget)} />
  {#if used}<button type="button" class="secondary" id="{kind}-remove" onclick={() => store.change({ ...store.doc!, [spec.key]: "" })}>{t("remove")}</button>{/if}
  <p class="hint">{t(spec.hint)}</p>
  {#if error}<p class="st bad" role="alert">{error}</p>{/if}
</div>

<style>
  .themes { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: var(--s2); margin: var(--s2) 0 var(--s3); }
  .theme { width: 100%; min-width: 0; align-items: stretch; text-align: center; display: flex; flex-direction: column; gap: var(--s1); padding: var(--s1); background: var(--card); border: 1px solid var(--line); border-radius: var(--radius); color: var(--text); cursor: pointer; font: inherit; font-size: 13px; transition: border-color 0.15s ease-out; }
  .theme:hover { border-color: var(--accent); }
  .theme .shot { display: block; }
  .theme img { width: 100%; aspect-ratio: 1220 / 708; object-fit: cover; border-radius: calc(var(--radius) - 4px); }
  .shot { position: relative; max-width: 100%; }
  .shot img { display: block; width: 100%; }
  .deckkeys { position: absolute; inset: 0; display: grid; grid-template-columns: repeat(5, 1fr); grid-template-rows: repeat(3, 1fr); gap: 2%; padding: 2%; pointer-events: none; }
  .deckkeys i { border: 1.5px solid rgba(255, 255, 255, 0.7); border-radius: 8%; box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.45); }
  .deckkeys i.wide { grid-column: span 2; }
</style>
