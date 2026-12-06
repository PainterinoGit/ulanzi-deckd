<script lang="ts">
  // One block of a mod: its values as sliders.
  import { t } from "../lib/i18n";
  import { BLOCKS } from "./blocks";

  let { block, index, first, last, onchange, onremove, onmove }:
    { block: Record<string, any>; index: number; first: boolean; last: boolean; onchange: (patch: Record<string, unknown>) => void; onremove: () => void; onmove: (by: number) => void } = $props();
  const kind = $derived(BLOCKS[block.type]);
</script>

<li class="block" id="block-{index}">
  <div class="head">
    <strong>{kind?.label ?? block.type}</strong>
    <span class="row">
      <button type="button" class="secondary small" aria-label={t("modUp")} disabled={first} onclick={() => onmove(-1)}>↑</button>
      <button type="button" class="secondary small" aria-label={t("modDown")} disabled={last} onclick={() => onmove(1)}>↓</button>
      <button type="button" class="secondary small" aria-label={t("delete")} onclick={onremove}>✕</button>
    </span>
  </div>
  {#if kind?.choice}
    <div class="field"><label for="block-{index}-{kind.choice.key}">{kind.choice.label}</label>
      <select id="block-{index}-{kind.choice.key}" value={block[kind.choice.key]} onchange={(e) => onchange({ [kind.choice!.key]: e.currentTarget.value })}>
        {#each kind.choice.options as [value, label] (value)}<option {value}>{label}</option>{/each}
      </select></div>
  {/if}
  {#each kind?.params ?? [] as p (p.key)}
    <div class="field"><label for="block-{index}-{p.key}">{p.label}: {block[p.key]}</label>
      <input type="range" id="block-{index}-{p.key}" min={p.min} max={p.max} step={p.step} value={block[p.key]} oninput={(e) => onchange({ [p.key]: Number(e.currentTarget.value) })} /></div>
  {/each}
</li>
