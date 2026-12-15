<script lang="ts">
  import { api } from "../lib/api.svelte";
  import { BACK, carriesExtras, deleteKey, extraOk, FOLDER, NONE, pageTree, shownKind, showable, updateKey, type Action, type Key } from "../lib/doc";
  import { groupName, t } from "../lib/i18n";
  import Icon from "../lib/Icon.svelte";
  import { icons, want } from "../lib/icons.svelte";
  import type { Store } from "../lib/store.svelte";
  import { dragged, ICON, iconPath } from "./drag";
  import Field from "./Field.svelte";
  import PluginPage from "./PluginPage.svelte";
  import IconPicker from "./IconPicker.svelte";

  let { store, catalog, selected }: { store: Store; catalog: Action[]; selected: string } = $props();
  const key = $derived(store.doc?.pages[store.page]?.keys[selected]);
  const known = $derived(catalog.find((a) => a.id === key?.action));
  const shown = $derived(key ? shownKind(key, catalog) : "");
  const shownAction = $derived(catalog.find((a) => a.id === "com.deckd.widget." + shown));
  /** The old way: the widget is the key's action, its options flat in `param`. */
  const legacy = $derived(!!known && showable(known));
  const states = $derived(Math.max(known?.states ?? 1, key?.icons?.length ?? 0, 1));
  let picking = $state<number | null>(null);
  type Press = "press" | "double" | "long";
  const PRESSES = [["press", "pressTap"], ["double", "pressDouble"], ["long", "pressLong"]] as const;
  let pressed = $state<Press>("press");
  $effect(() => {
    store.page;
    selected;
    picking = null;
    pressed = "press";
  });
  const tab = $derived<Press>(carriesExtras(known) ? pressed : "press");
  const extra = $derived(tab === "press" ? undefined : key?.[tab]);
  const extraKnown = $derived(catalog.find((a) => a.id === extra?.action));
  const extraGroups = $derived([...new Set(catalog.filter(extraOk).map((a) => a.group))]);
  function setExtra(slot: "double" | "long", id: string) {
    const next = catalog.find((a) => a.id === id);
    const other = pageTree(store.doc!).find((p) => p.id !== store.page)?.id ?? store.page;
    change((k) => {
      if (!next) delete k[slot];
      else k[slot] = { action: id, param: id === FOLDER ? { ProfileUUID: other } : structuredClone(next.defaults) };
    });
  }
  /** Bound to the tab it is made for: a late answer must not land in the tab shown by then. */
  const writeExtra = (slot: "double" | "long") => (patch: Record<string, unknown>, where?: string) =>
    changeAt(where ?? here, (k) => { if (k[slot]) k[slot].param = { ...k[slot].param, ...patch }; });
  $effect(() => void want(key?.icons ?? []));

  const here = $derived(`${store.page}/${selected}`);
  function changeAt(where: string, fn: (k: Key) => void) {
    const [page, slot] = where.split("/");
    store.change(updateKey(store.doc!, page, slot, fn));
  }
  const change = (fn: (k: Key) => void) => changeAt(here, fn);
  // A key without a font of its own is drawn with the profile's: shown so, and kept so when one value changes.
  const look = $derived<Record<string, any>>({ ...store.doc?.font, ...key?.font });
  const font = (name: string, v: unknown) => { const all = store.doc!.font; change((k) => void (k.font = { ...all, ...k.font, [name]: v })); };
  const colour = $derived("#" + Number(look.Color ?? 0xffffff).toString(16).padStart(6, "0"));

  const testable = $derived(!!known && !known.display && key?.action !== FOLDER && key?.action !== BACK && key?.action !== NONE && !["com.deckd.widget", "com.deckd.sequence"].includes(key?.action ?? ""));
  let tried = $state("");
  async function test() {
    tried = "";
    const r = await api("POST", "/api/editor/press", { page: store.page, slot: selected });
    if (r.status !== 200) tried = t("problem", r.data.error || r.status);
  }

  /** Display and function are apart: the widget lands in `param.shown`, and an old widget action becomes "no function". */
  function setShown(kind: string) {
    const w = catalog.find((a) => a.id === "com.deckd.widget." + kind);
    change((k) => {
      if (legacy) (k.action = NONE), (k.param = {}), delete k.double, delete k.long;
      if (!w) delete k.param.shown;
      else k.param = { ...k.param, shown: w.fields.length ? { kind, ...structuredClone(w.defaults) } : kind };
    });
  }
  function setShownOptions(patch: Record<string, unknown>, where?: string) {
    changeAt(where ?? here, (k) => void (k.param = { ...k.param, shown: { kind: shown, ...(typeof k.param.shown === "object" ? k.param.shown : {}), ...patch } }));
  }
  function setAction(id: string) {
    const next = catalog.find((a) => a.id === id);
    if (next) change((k) => {
      k.action = id;
      k.param = structuredClone(next.defaults);
      // A plugin draws its own key: the old action's icon and name would stay in the editor.
      if (next.group.startsWith("plugin:")) (k.icons = []), (k.title = next.name);
      if (!carriesExtras(next)) delete k.double, delete k.long;
    });
  }
  let dropFailed = $state("");
  async function dropIcon(e: DragEvent, state: number) {
    const icon = dragged(e);
    if (!icon) return;
    e.preventDefault();
    const where = `${here}/${state}`;
    dropFailed = "";
    const r = await api("POST", iconPath(icon), icon.body);
    // The picker stays: the next state is often dragged right after.
    if (r.status === 200) setIcon(where, r.data.icon, false);
    else dropFailed = t("problem", r.data.error || r.status);
  }
  /** `where`: "page/slot/state". */
  function setIcon(where: string, ref: string, done = true) {
    const state = Number(where.split("/")[2]);
    if (done && where === `${here}/${picking}`) picking = null;
    changeAt(where, (k) => {
      const list = [...(k.icons ?? [])];
      while (list.length <= state) list.push("");
      list[state] = ref;
      while (list.length && !list.at(-1)) list.pop();
      k.icons = list;
    });
  }
  /** The first variant of a family stands for it in the action list. */
  const rep = (id: string) => { const f = catalog.find((a) => a.id === id)?.family; return f ? catalog.find((a) => a.family === f)!.id : id; };
  const variants = $derived(known?.family ? catalog.filter((a) => a.family === known.family) : []);
  /** The groups of the actions in catalog order: the dropdown shows what belongs together. */
  const groups = $derived([...new Set(catalog.filter((a) => a.id !== FOLDER).map((a) => a.group))]);
</script>

{#if key}
  <section class="settings panel" aria-label={t("keyTitle", selected)}>
    <div class="head">
      <h2>{shownAction && !legacy ? shownAction.name : known ? known.name : key.action}</h2>
      <button type="button" class="secondary icon" id="s-delete" aria-label={t("delete")} title="{t('delete')} (Entf)" onclick={() => store.change(deleteKey(store.doc!, store.page, selected))}><Icon name="trash" /></button>
    </div>
    {#if carriesExtras(known)}
      <div class="tabs2 presses" role="tablist">
        {#each PRESSES as [id, word] (id)}
          <button type="button" role="tab" class="secondary" id="tab-{id}" aria-selected={tab === id} onclick={() => (pressed = id)}>{t(word)}</button>
        {/each}
      </div>
    {/if}
    {#if tab !== "press"}
      <div class="field"><label for="s-extra">{t("action")}</label>
        <select id="s-extra" value={extra?.action ?? ""} onchange={(e) => setExtra(tab as "double" | "long", e.currentTarget.value)}>
          <option value="">{t("noExtra")}</option>
          {#if extra && !(extraKnown && extraOk(extraKnown))}<option value={extra.action}>{extra.action}</option>{/if}
          {#each extraGroups as g (g)}
            <optgroup label={groupName(g)}>{#each catalog.filter((a) => a.group === g && extraOk(a)) as a}<option value={a.id}>{a.name}</option>{/each}</optgroup>
          {/each}
        </select></div>
      {#if extra?.action === FOLDER}
        <div class="field"><label for="s-page">{t("targetPage")}</label>
          <select id="s-page" value={extra.param?.ProfileUUID} onchange={(e) => writeExtra(tab as "double" | "long")({ ProfileUUID: e.currentTarget.value })}>
            {#each pageTree(store.doc!) as p}<option value={p.id}>{store.doc!.pages[p.id].name || p.id.slice(0, 8)}</option>{/each}
          </select></div>
      {:else if extra && extraKnown}
        {#each extraKnown.fields as f (selected + store.page + tab + extra.action + f.key)}
          <Field field={f} param={extra.param} at={here} onchange={writeExtra(tab as "double" | "long")} />
        {/each}
      {/if}
    {:else}
    {#if known && known.id !== FOLDER && known.id !== BACK}
      <div class="field"><label for="s-action">{t("action")}</label>
        <select id="s-action" value={rep(key.action)} onchange={(e) => setAction(e.currentTarget.value)}>
          {#each groups as g (g)}
            <optgroup label={groupName(g)}>{#each catalog.filter((a) => a.group === g && a.id !== FOLDER && (a.id !== "com.deckd.widget" || key.action === a.id) && (!showable(a) || key.action === a.id) && rep(a.id) === a.id) as a}<option value={a.id}>{a.family ?? a.name}</option>{/each}</optgroup>
          {/each}
        </select></div>
      {#if variants.length}
        <div class="field"><label for="s-variant">{t("variant")}</label>
          <select id="s-variant" value={key.action} onchange={(e) => setAction(e.currentTarget.value)}>
            {#each variants as a}<option value={a.id}>{a.name}</option>{/each}
          </select></div>
      {/if}
    {/if}

    {#if key.action === FOLDER}
      <div class="field"><label for="s-page">{t("targetPage")}</label>
        <select id="s-page" value={key.param?.ProfileUUID} onchange={(e) => { const to = e.currentTarget.value; change((k) => void (k.param = { ...k.param, ProfileUUID: to })); }}>
          {#each pageTree(store.doc!) as p}<option value={p.id}>{store.doc!.pages[p.id].name || p.id.slice(0, 8)}</option>{/each}
        </select></div>
      <div class="row"><button type="button" class="secondary wide" id="open-folder" onclick={() => store.open(key.param.ProfileUUID)}>{t("openFolder")}</button></div>
    {:else if known && !known.group.startsWith("plugin:")}
      {#each known.fields as f (selected + store.page + key.action + f.key)}
        <Field field={f} param={key.param} at={here} onchange={(patch, where) => changeAt(where ?? here, (k) => void (k.param = { ...k.param, ...patch }))} />
      {/each}
    {:else}
      {#key `${here} ${key.action}`}
        <PluginPage page={store.page} slot={selected} dirty={store.dirty}>
          {#snippet unknown()}
            <!-- A plugin deckd knows is only waiting to be saved. -->
            {#if !known}
              <p class="hint">{t("unknownAction")}</p>
              <pre>{JSON.stringify(key.param, null, 1)}</pre>
            {/if}
          {/snippet}
        </PluginPage>
      {/key}
    {/if}

    {#if testable}
      <div class="row"><button type="button" class="secondary wide" id="s-test" disabled={store.dirty} onclick={test}>{t("testKey")}</button></div>
      {#if store.dirty}<p class="hint">{t("saveFirstTest")}</p>{/if}
      {#if tried}<p class="st bad" role="alert">{tried}</p>{/if}
    {/if}

    <h3>{t("icon")}</h3>
    {#if !known?.drawn || legacy}
      <div class="field"><label for="s-shown">{t("shown")}</label>
        <select id="s-shown" value={shown} onchange={(e) => setShown(e.currentTarget.value)}>
          <option value="">{t("shownIcon")}</option>
          {#each catalog.filter(showable) as a (a.id)}<option value={a.id.slice("com.deckd.widget.".length)}>{a.name}</option>{/each}
        </select></div>
      {#if shownAction && !legacy}
        {#each shownAction.fields as f (selected + store.page + shown + f.key)}
          <Field field={f} param={typeof key.param.shown === "object" ? key.param.shown : {}} at={here} onchange={setShownOptions} />
        {/each}
      {/if}
    {/if}
    {#if shown || known?.drawn}
      <div class="iconslot"><div class="preview"><img src={(shownAction ?? known)?.drawn?.icon} alt="" /></div><p class="hint">{t("drawnHint")}</p></div>
    {:else}
      {#each Array(states) as _, i}
        <div class="iconslot" class:editing={picking === i} data-icon-state={i} role="group" ondragover={(e) => e.dataTransfer?.types.includes(ICON) && e.preventDefault()} ondrop={(e) => dropIcon(e, i)}>
          <button type="button" class="preview" aria-label="{t('edit')} {states > 1 ? t('iconState', i + 1) : ''}" onclick={() => (picking = i)}>{#if icons[key.icons?.[i]]}<img src={icons[key.icons[i]]} alt="" draggable="false" />{/if}</button>
          <div class="grow">
            {#if states > 1}<span class="hint">{t("iconState", i + 1)}</span>{/if}
            <div class="pair">
              <button type="button" class="secondary edit" onclick={() => (picking = i)}>{t("edit")}</button>
              {#if key.icons?.[i]}<button type="button" class="secondary drop icon" aria-label={t("remove")} title={t("remove")} onclick={() => setIcon(`${here}/${i}`, "")}><Icon name="trash" /></button>{/if}
            </div>
          </div>
        </div>
      {/each}
      {#if dropFailed}<p class="st bad" role="alert">{dropFailed}</p>{/if}
      {#if picking !== null}{#key picking}<IconPicker at="{here}/{picking}" onpick={(ref, where) => setIcon(where, ref)} onclose={() => (picking = null)} />{/key}{/if}

      <h3>{t("title2")}</h3>
      <div class="field"><label class="sr-only" for="s-title">{t("title2")}</label><input type="text" id="s-title" value={key.title} onchange={(e) => { const v = e.currentTarget.value; change((k) => void (k.title = v)); }} /></div>
      <label class="switch"><input type="checkbox" id="s-show" role="switch" checked={look.ShowTitle !== false} onchange={(e) => font("ShowTitle", e.currentTarget.checked)} /> <span>{t("showTitle")}</span></label>
      <div class="three">
        <label>{t("align")}<select id="s-align" value={look.Align ?? "bottom"} onchange={(e) => font("Align", e.currentTarget.value)}>
          <option value="top">{t("alignTop")}</option><option value="middle">{t("alignMiddle")}</option><option value="bottom">{t("alignBottom")}</option></select></label>
        <label>{t("size")}<input type="number" id="s-size" min="4" max="40" value={look.Size ?? 10} onchange={(e) => e.currentTarget.value && font("Size", Number(e.currentTarget.value))} /></label>
        <label>{t("colour")}<input type="color" id="s-colour" value={colour} onchange={(e) => font("Color", parseInt(e.currentTarget.value.slice(1), 16))} /></label>
      </div>
    {/if}
    {/if}
  </section>
{/if}
