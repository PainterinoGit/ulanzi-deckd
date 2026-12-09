<script lang="ts">
  import { api } from "../lib/api.svelte";
  import { extraOk, type Action } from "../lib/doc";
  import { groupName, localCatalog, t } from "../lib/i18n";
  import Field from "./Field.svelte";

  type Step = { action: string; param?: Record<string, any>; wait?: number };
  let { value, onchange, at = "" }: { value: Step[]; onchange: (steps: Step[]) => void; at?: string } = $props();
  const MAX = 20;
  let catalog = $state.raw<Action[]>([]);
  api("GET", "/api/editor/catalog").then((r) => (catalog = Array.isArray(r.data) ? localCatalog(r.data) : [])).catch(() => {});
  const choices = $derived(catalog.filter((a) => extraOk(a) && a.id !== "com.deckd.sequence"));
  const groups = $derived([...new Set(choices.map((a) => a.group))]);

  const put = (i: number, step: Step) => onchange(value.map((s, j) => (j === i ? step : s)));
  const setAction = (i: number, id: string) => put(i, { ...value[i], action: id, param: structuredClone(catalog.find((a) => a.id === id)?.defaults ?? {}) });
  const move = (i: number, d: number) => {
    const next = [...value];
    [next[i], next[i + d]] = [next[i + d], next[i]];
    onchange(next);
  };
</script>

<div class="steps">
  {#each value as step, i (i)}
    {@const known = catalog.find((a) => a.id === step.action)}
    <div class="step panel">
      <div class="row">
        <span class="n">{i + 1}</span>
        <select aria-label={t("action")} value={step.action} onchange={(e) => setAction(i, e.currentTarget.value)}>
          <option value="">{t("pauseOnly")}</option>
          {#if step.action && !known}<option value={step.action}>{step.action}</option>{/if}
          {#each groups as g (g)}
            <optgroup label={groupName(g)}>{#each choices.filter((a) => a.group === g) as a}<option value={a.id}>{a.name}</option>{/each}</optgroup>
          {/each}
        </select>
        <button type="button" class="secondary icon" aria-label={t("moveUp")} disabled={i === 0} onclick={() => move(i, -1)}>↑</button>
        <button type="button" class="secondary icon" aria-label={t("moveDown")} disabled={i === value.length - 1} onclick={() => move(i, 1)}>↓</button>
        <button type="button" class="secondary icon" aria-label={t("delete")} onclick={() => onchange(value.filter((_, j) => j !== i))}>✕</button>
      </div>
      <label class="wait">{t("waitBefore")}
        <input type="number" min="0" max="600000" step="100" value={step.wait ?? 0} onchange={(e) => put(i, { ...step, wait: Math.max(0, Number(e.currentTarget.value) || 0) })} />
      </label>
      {#if known}
        {#each known.fields as f (i + step.action + f.key)}
          <Field field={f} param={step.param ?? {}} {at} onchange={(patch) => put(i, { ...step, param: { ...step.param, ...patch } })} />
        {/each}
      {/if}
    </div>
  {/each}
  <button type="button" class="secondary" id="add-step" disabled={value.length >= MAX} onclick={() => onchange([...value, { action: "", param: {}, wait: 0 }])}>{t("addStep")}</button>
</div>

<style>
  .steps { display: grid; gap: 8px; }
  .step { display: grid; gap: 6px; padding: 8px; }
  .row { display: flex; gap: 4px; align-items: center; }
  .row select { flex: 1; min-width: 0; }
  .n { opacity: 0.6; min-width: 1.5em; }
  .wait { display: flex; gap: 8px; align-items: center; }
  .wait input { width: 6em; }
</style>
