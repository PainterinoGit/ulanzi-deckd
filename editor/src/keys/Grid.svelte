<script lang="ts">
  import { addFolder, addKey, copyKey, FOLDER, moveKey, parentOf, BACK, SLOTS, type Action } from "../lib/doc";
  import { lang, t } from "../lib/i18n";
  import { icons, want } from "../lib/icons.svelte";
  import type { Store } from "../lib/store.svelte";

  let { store, catalog, selected = $bindable() }: { store: Store; catalog: Action[]; selected: string } = $props();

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
    } else if (kind === "action") {
      const action = catalog.find((a) => a.id === id);
      if (!action) return;
      store.change(action.id === FOLDER ? addFolder(doc, store.page, slot, action.name[lang], t("backKey")).doc : addKey(doc, store.page, slot, action, lang));
    }
    selected = slot;
  }
</script>

<div class="grid" role="group" aria-label={t("tabKeys")}>
  {#each SLOTS as slot (slot)}
    {@const k = keys[slot]}
    <button type="button" class="key" class:selected={selected === slot} class:empty={!k} data-slot={slot}
      aria-pressed={selected === slot} aria-label={k ? k.title || name(k.action) : t("emptyKey")}
      draggable={k ? "true" : "false"} ondragstart={(e) => e.dataTransfer?.setData("text/plain", `key:${slot}`)}
      ondragover={(e) => e.preventDefault()} ondrop={(e) => drop(e, slot)}
      onclick={() => (selected = slot)} ondblclick={() => follow(slot)}>
      {#if k}
        {#if icons[k.icons?.[0]]}<img src={icons[k.icons[0]]} alt="" />{:else}<span class="kind">{name(k.action)}</span>{/if}
        {#if k.font?.ShowTitle !== false && k.title}
          <span class="title" data-align={k.font?.Align ?? "bottom"} style:color={colour(k.font?.Color)}>{k.title}</span>
        {/if}
      {/if}
    </button>
  {/each}
  <div class="display" aria-hidden="true">{t("clock")}</div>
</div>
