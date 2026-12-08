<script lang="ts">
  import { api } from "../lib/api.svelte";
  import { BACK, clockPage, copyKey, FOLDER, moveKey, parentOf, SCREEN, SLOTS, type Action } from "../lib/doc";
  import { t } from "../lib/i18n";
  import { icons, want } from "../lib/icons.svelte";
  import type { Store } from "../lib/store.svelte";

  let { store, catalog, selected = $bindable(), onadd }: { store: Store; catalog: Action[]; selected: string; onadd: (slot: string, a: Action) => void } = $props();

  const keys = $derived(store.doc?.pages[store.page]?.keys ?? {});
  const drawnBy = (id?: string) => catalog.find((a) => a.id === id)?.drawn;
  const background = $derived(store.doc?.clock_background ?? "");
  $effect(() => void want([...Object.values(keys).map((k) => k.icons?.[0] ?? ""), background]));

  const name = (id: string) => catalog.find((a) => a.id === id)?.name ?? id.split(".").pop();
  const colour = (n: unknown) => "#" + Number(n ?? 0xffffff).toString(16).padStart(6, "0");

  function follow(slot: string) {
    const k = keys[slot];
    if (k?.action === FOLDER) store.open(k.param.ProfileUUID);
    else if (k?.action === BACK) store.open(parentOf(store.doc!, store.page));
  }

  async function followClock() {
    // Until the profile names a folder, deckd.toml's choice counts.
    const name = store.doc?.clock_folder || (await api("GET", "/api/status").then((r) => r.data.config?.clock_folder).catch(() => ""));
    const page = store.doc && clockPage(store.doc, name);
    if (page) store.open(page);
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
    {@const drawn = drawnBy(k?.action)}
    {@const picture = drawn?.icon ?? icons[k?.icons?.[0] ?? ""]}
    {@const title = drawn?.title ?? k?.title}
    {@const more = [k?.double && t("pressDouble"), k?.long && t("pressLong")].filter(Boolean)}
    <button type="button" class="key" class:selected={selected === slot} class:empty={!k} data-slot={slot}
      aria-pressed={selected === slot} aria-label={k ? [title || name(k.action), ...more].join(", ") : t("emptyKey")}
      draggable={k ? "true" : "false"} ondragstart={(e) => e.dataTransfer?.setData("text/plain", `key:${slot}`)}
      ondragover={(e) => e.preventDefault()} ondrop={(e) => drop(e, slot)}
      onclick={() => (selected = slot)} ondblclick={() => follow(slot)}>
      {#if more.length}<span class="more" aria-hidden="true"></span>{/if}
      {#if k}
        {#if picture}<img src={picture} alt="" />{:else}<span class="kind">{name(k.action)}</span>{/if}
        {#if look.ShowTitle !== false && title}
          <span class="title" data-align={look.Align ?? "bottom"} style:color={colour(look.Color)}>{title}</span>
        {/if}
      {/if}
    </button>
  {/each}
  <button type="button" class="display" class:selected={selected === SCREEN} data-screen aria-pressed={selected === SCREEN} onclick={() => (selected = SCREEN)} ondblclick={followClock}>
    {#if background && icons[background]}<img src={icons[background]} alt="" />{/if}
    <span>{t("clock")}</span>
  </button>
</div>
