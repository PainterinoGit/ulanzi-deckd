<script lang="ts">
  import { BACK, copyKey, FOLDER, moveKey, parentOf, SLOTS, type Action } from "../lib/doc";
  import { lang, t } from "../lib/i18n";
  import { icons, want } from "../lib/icons.svelte";
  import type { Store } from "../lib/store.svelte";

  let { store, catalog, selected = $bindable(), onadd }: { store: Store; catalog: Action[]; selected: string; onadd: (slot: string, a: Action) => void } = $props();

  const keys = $derived(store.doc?.pages[store.page]?.keys ?? {});
  $effect(() => void want(Object.values(keys).map((k) => k.icons?.[0] ?? "")));

  const name = (id: string) => catalog.find((a) => a.id === id)?.name[lang] ?? id.split(".").pop();
  const colour = (n: unknown) => "#" + Number(n ?? 0xffffff).toString(16).padStart(6, "0");

  function follow(slot: string) {
    const k = keys[slot];
    if (k?.action === FOLDER) store.open(k.param.ProfileUUID);
    else if (k?.action === BACK) store.open(parentOf(store.doc!, store.page));
  }

  function drop(e: DragEvent, slot: string) {
    e.preventDefault();
    const [kind, id] = (e.dataTransfer?.getData("text/plain") ?? "").split(":");
    const doc = store.doc!;
    if (kind === "key") {
      const at = { page: store.page, slot: id };
      store.change(e.ctrlKey ? copyKey(doc, at, { page: store.page, slot }) : moveKey(doc, store.page, id, slot));
    }
    selected = slot;
    const action = kind === "action" ? catalog.find((a) => a.id === id) : undefined;
    if (action) onadd(slot, action);
  }
</script>

<div class="grid" role="group" aria-label={t("tabKeys")}>
  {#each SLOTS as slot (slot)}
    {@const k = keys[slot]}
    {@const look = { ...store.doc?.font, ...k?.font }}
    <button type="button" class="key" class:selected={selected === slot} class:empty={!k} data-slot={slot}
      aria-pressed={selected === slot} aria-label={k ? k.title || name(k.action) : t("emptyKey")}
      draggable={k ? "true" : "false"} ondragstart={(e) => e.dataTransfer?.setData("text/plain", `key:${slot}`)}
      ondragover={(e) => e.preventDefault()} ondrop={(e) => drop(e, slot)}
      onclick={() => (selected = slot)} ondblclick={() => follow(slot)}>
      {#if k}
        {#if icons[k.icons?.[0]]}<img src={icons[k.icons[0]]} alt="" />{:else}<span class="kind">{name(k.action)}</span>{/if}
        {#if look.ShowTitle !== false && k.title}
          <span class="title" data-align={look.Align ?? "bottom"} style:color={colour(look.Color)}>{k.title}</span>
        {/if}
      {/if}
    </button>
  {/each}
  <div class="display" aria-hidden="true">{t("clock")}</div>
</div>
