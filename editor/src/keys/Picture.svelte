<script lang="ts">
  // A picture for the deck itself: cut to its size here, kept in the profile.
  import { api } from "../lib/api.svelte";
  import { t } from "../lib/i18n";
  import { icons, want } from "../lib/icons.svelte";
  import type { Store } from "../lib/store.svelte";
  import { cover } from "./resize";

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

  async function choose(input: HTMLInputElement) {
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    error = "";
    try {
      const r = await api("POST", "/api/editor/screen-picture", { kind, data: await cover(file, spec.w, spec.h, spec.type) });
      if (r.status === 200) store.change({ ...store.doc!, [spec.key]: r.data.icon });
      else error = t("problem", r.data.error || r.status);
    } catch (e: any) {
      error = t("problem", e.message || String(e));
    }
  }
</script>

<div class="field screen">
  <label for="{kind}-file">{t(spec.label)}</label>
  {#if used && icons[used]}<img src={icons[used]} alt="" />{/if}
  <input type="file" id="{kind}-file" accept="image/png,image/jpeg" onchange={(e) => choose(e.currentTarget)} />
  {#if used}<button type="button" class="secondary" id="{kind}-remove" onclick={() => store.change({ ...store.doc!, [spec.key]: "" })}>{t("remove")}</button>{/if}
  <p class="hint">{t(spec.hint)}</p>
  {#if error}<p class="st bad" role="alert">{error}</p>{/if}
</div>
