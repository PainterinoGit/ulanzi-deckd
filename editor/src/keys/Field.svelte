<script lang="ts">
  import { api } from "../lib/api.svelte";
  import type { Field } from "../lib/doc";
  import { t } from "../lib/i18n";
  import Hotkey from "./Hotkey.svelte";
  import StepsPicker from "./StepsPicker.svelte";
  import WidgetPicker from "./WidgetPicker.svelte";

  // `at` names the key; an answer that arrives late still belongs to the key it was asked for.
  let { field, param, at, onchange }: { field: Field; param: Record<string, any>; at: string; onchange: (patch: Record<string, unknown>, at?: string) => void } = $props();
  const id = $derived("f-" + field.key);
  const value = $derived(param?.[field.key] ?? "");

  type Item = { value: string; label: string; [other: string]: string };
  let items = $state.raw<Item[] | null>(null);
  let problem = $state("");
  $effect(() => {
    if (field.type !== "list") return;
    const name = field.list;
    items = null;
    problem = "";
    api("GET", `/api/editor/list/${name}`).then((r) => {
      problem = r.data.error ?? "";
      items = problem ? null : (r.data.items ?? []);
    }).catch(() => {});
  });

  // Header lines are secret: they go to an encrypted file, the profile only keeps the id.
  let saved = $state(false);
  $effect(() => {
    if (field.type !== "secret" || !value) { saved = false; return; }
    api("GET", `/api/editor/secret/${value}`).then((r) => (saved = !!r.data.set)).catch(() => {});
  });
  async function saveSecret(e: Event & { currentTarget: HTMLTextAreaElement }) {
    const text = e.currentTarget.value;
    const id = String(value) || crypto.randomUUID().replaceAll("-", "");
    await api("POST", "/api/editor/secret", { id, value: text });
    saved = text.trim() !== "";
    e.currentTarget.value = "";
    if (!value) onchange({ [field.key]: id });
  }
  const set = (v: unknown) => onchange({ [field.key]: v });
  function pick(v: string) {
    const item = items?.find((i) => i.value === v);
    const also = Object.fromEntries(Object.entries(field.also ?? {}).map(([p, prop]) => [p, item?.[prop] ?? ""]));
    onchange({ [field.key]: v, ...also });
  }
  async function browse() {
    const [where, name, write] = [at, field.key, onchange];
    const r = await api("POST", "/api/editor/pick", { kind: field.type });
    if (r.data.path) write({ [name]: r.data.path }, where);
  }
  // What the stored value is called, for a value the list no longer offers.
  const stored = $derived(Object.entries(field.also ?? {}).map(([p]) => param?.[p]).find(Boolean) ?? value);
</script>

<div class="field">
  <label for={id}>{field.label}</label>
  {#if field.type === "choice"}
    <select {id} value={String(value)} onchange={(e) => set(e.currentTarget.value)}>
      {#if value === "" && !field.options?.some((o) => o.value === "")}<option value="">{t("notSet")}</option>{/if}
      {#if value !== "" && !field.options?.some((o) => o.value === String(value))}<option value={String(value)}>{value}</option>{/if}
      {#each field.options ?? [] as o}<option value={o.value}>{o.label}</option>{/each}
    </select>
  {:else if field.type === "list" && items}
    <select {id} value={String(value)} onchange={(e) => pick(e.currentTarget.value)}>
      {#if value === ""}<option value="">{t("notSet")}</option>{/if}
      {#if value !== "" && !items.some((i) => i.value === value)}<option value={String(value)}>{stored}</option>{/if}
      {#each items as i}<option value={i.value}>{i.label}</option>{/each}
    </select>
  {:else if field.type === "widgets"}
    <WidgetPicker value={Array.isArray(value) ? value : []} onchange={set} />
  {:else if field.type === "steps"}
    <StepsPicker value={Array.isArray(value) ? value : []} {at} onchange={set} />
  {:else if field.type === "secret"}
    <textarea {id} rows="3" spellcheck="false" placeholder={saved ? t("secretSet") : "Authorization: Bearer ..."} onchange={saveSecret}></textarea>
  {:else if field.type === "hotkey"}
    <Hotkey {id} {value} onchange={set} />
  {:else if field.type === "number"}
    <input type="number" {id} {value} onchange={(e) => e.currentTarget.value !== "" && set(Number(e.currentTarget.value))} />
  {:else}
    <input type="text" {id} {value} spellcheck="false" onchange={(e) => set(e.currentTarget.value)} />
  {/if}
  {#if field.type === "program" || field.type === "sound"}
    <div class="row"><button type="button" class="secondary" id="browse-{field.key}" onclick={browse}>{t("browse")}</button></div>
  {/if}
  {#if problem}<p class="hint">{t("listError_" + problem)}</p>{/if}
</div>
