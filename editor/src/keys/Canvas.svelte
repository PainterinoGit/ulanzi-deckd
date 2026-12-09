<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import { api } from "../lib/api.svelte";
  import { arrange, CARD, clockTarget, layout, link, links, moveCard, moveLink, retarget, setClock, unlink as cut, type At } from "../lib/canvas";
  import { FOLDER, SCREEN, SLOTS, type Action } from "../lib/doc";
  import { t } from "../lib/i18n";
  import { icons, want } from "../lib/icons.svelte";
  import type { Store } from "../lib/store.svelte";

  let { store, catalog, selected, onpick, tail, foot }: { store: Store; catalog: Action[]; selected: string; onpick: (page: string, slot: string) => void; tail: Snippet; foot: Snippet } = $props();

  const COLOURS = ["#22c55e", "#60a5fa", "#f59e0b", "#e879f9", "#2dd4bf", "#f87171"];
  const NUDGE: Record<string, At> = { ArrowLeft: [-10, 0], ArrowRight: [10, 0], ArrowUp: [0, -10], ArrowDown: [0, 10] };
  type Drag =
    | { kind: "card"; page: string; x: number; y: number; from: At; to?: At }
    | { kind: "pan"; x: number; y: number; from: At }
    | { kind: "link"; page: string; slot: string; x: number; y: number; to?: At; over?: string; ok?: boolean }
    // The start dot of a line, moved onto another key; `snap` is the empty key it would dock to.
    | { kind: "start"; id: string; page: string; slot: string; to: string; x: number; y: number; at?: At; snap?: { page: string; slot: string } }
    // The end of a line, moved onto another card.
    | { kind: "end"; id: string; page: string; slot: string; from: string; x: number; y: number; at?: At; over?: string; ok?: boolean };

  /** How close, in card pixels, the pointer must come to an empty key for the line's start to dock to it. */
  const SNAP = 26;

  let surface = $state<HTMLElement>();
  let pan = $state.raw<At>([24, 24]);
  let zoom = $state(1);
  let drag = $state.raw<Drag>();
  let pointed = $state("");
  let picked = $state("");
  let note = $state("");
  /** deckd.toml's clock folder, which counts until the profile names one. */
  let fallback = $state("");
  onMount(() => void api("GET", "/api/status").then((r) => (fallback = r.data.config?.clock_folder ?? "")).catch(() => {}));

  const doc = $derived(store.doc!);
  const places = $derived.by(() => {
    const all = layout(doc);
    if (drag?.kind === "card" && drag.to) all[drag.page] = drag.to;
    return all;
  });
  $effect(() => void want(Object.values(doc.pages).flatMap((p) => Object.values(p.keys).map((k) => k.icons?.[0] ?? ""))));

  /** The centre of a key on its card (keys 32 px, 4 px apart, 10 px in, below a 36 px head). */
  const keyAt = (page: string, slot: string): At => {
    const [column, row] = slot.split("_").map(Number);
    // The wide display covers two places.
    return [places[page][0] + 26 + (slot === SCREEN ? 3.5 : column) * 36, places[page][1] + 52 + row * 36];
  };
  /** Where a link's line starts: the dot at the key's corner, clear of its picture. */
  const dotAt = (page: string, slot: string): At => {
    const [x, y] = keyAt(page, slot);
    return [x + 12, y + 12];
  };
  /** Where a line ends: the left edge of the page's card, by its name. */
  const endAt = (to: string): At => [places[to][0], places[to][1] + 18];
  const curve = ([x1, y1]: At, [x2, y2]: At) => {
    const bend = Math.max(60, Math.abs(x2 - x1) / 2);
    return `M${x1} ${y1}C${x1 + bend} ${y1} ${x2 - bend} ${y2} ${x2} ${y2}`;
  };
  /** One key may start several lines; the folder key's own keeps the short name. */
  const lineId = (l: { page: string; slot: string; to: string }) => {
    const key = doc.pages[l.page].keys[l.slot];
    return key.action === FOLDER && key.param?.ProfileUUID === l.to ? `${l.page}:${l.slot}` : `${l.page}:${l.slot}:${l.to}`;
  };
  const clockTo = $derived(clockTarget(doc, fallback));
  const lines = $derived(
    [
      ...links(doc).map((l) => ({ ...l, id: lineId(l), own: doc.pages[l.page].keys[l.slot].action === FOLDER && doc.pages[l.page].keys[l.slot].param?.ProfileUUID === l.to })),
      ...(clockTo && doc.pages[doc.start_page] ? [{ page: doc.start_page, slot: SCREEN, to: clockTo, id: "clock", own: false }] : []),
    ].map((l, i) => ({ ...l, colour: COLOURS[i % COLOURS.length], d: curve(dotAt(l.page, l.slot), endAt(l.to)) })),
  );
  /** Pointing at a card or line brings its lines forward. */
  const near = (l: { id: string; page: string; to: string }) => l.id === pointed || l.page === pointed || l.to === pointed;
  const anyNear = $derived(lines.some(near));

  const chosen = $derived(lines.find((l) => l.id === picked));
  /** The empty key (or the line's own) nearest to a point, if one is close enough to dock to. */
  function nearestKey(at: At, own: { page: string; slot: string }) {
    let best: { page: string; slot: string } | undefined;
    let far = SNAP;
    for (const page of Object.keys(doc.pages))
      for (const slot of SLOTS) {
        if (doc.pages[page].keys[slot] && !(page === own.page && slot === own.slot)) continue;
        const [x, y] = keyAt(page, slot);
        const d = Math.hypot(at[0] - x, at[1] - y);
        if (d < far) [far, best] = [d, { page, slot }];
      }
    return best;
  }
  /** The profile with every card place saved: a new or removed link must not shuffle the cards. */
  const kept = () => moveCard(doc, store.page, places[store.page]);
  /** Removes the picked line; false when no line is picked. */
  export function unlink(): boolean {
    const there = chosen;
    if (there) store.change(cut(kept(), there.page, there.slot, there.to));
    picked = "";
    return !!there;
  }
  function elsewhere(e: PointerEvent) {
    if (!surface?.contains(e.target as Node)) picked = "";
  }

  const cardUnder = (e: Event) => (e.target as Element)?.closest?.("[data-card]")?.getAttribute("data-card") ?? undefined;
  /** Where the pointer is on the surface, in card coordinates. */
  function inWorld(e: PointerEvent): At {
    const box = surface!.getBoundingClientRect();
    return [(e.clientX - box.left - pan[0]) / zoom, (e.clientY - box.top - pan[1]) / zoom];
  }

  function grabKey(e: PointerEvent, page: string, slot: string) {
    if (e.button !== 0) return;
    e.preventDefault();
    // Touch would keep every later event on this key.
    (e.target as Element).releasePointerCapture?.(e.pointerId);
    note = picked = "";
    drag = { kind: "link", page, slot, x: e.clientX, y: e.clientY };
  }

  /** The start (`end` false) or end dot of a line: press and drag it onto another key or card; a plain press picks the line. */
  function grabDot(e: PointerEvent, l: (typeof lines)[number], end: boolean) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    note = "";
    picked = l.id;
    const base = { id: l.id, page: l.page, slot: l.slot, x: e.clientX, y: e.clientY };
    drag = end ? { kind: "end", ...base, from: l.to } : { kind: "start", ...base, to: l.to };
  }

  const action = (id: string) => catalog.find((a) => a.id === id);

  function zoomTo(next: number, x = (surface?.clientWidth ?? 0) / 2, y = (surface?.clientHeight ?? 0) / 2) {
    next = Math.min(1.5, Math.max(0.2, next));
    pan = [x - ((x - pan[0]) * next) / zoom, y - ((y - pan[1]) * next) / zoom];
    zoom = next;
  }

  function showAll() {
    const [w, h] = [surface?.clientWidth ?? 0, surface?.clientHeight ?? 0];
    if (!w || !h) return;
    const all = Object.values(places);
    const [left, top] = [Math.min(...all.map((p) => p[0])), Math.min(...all.map((p) => p[1]))];
    const wide = Math.max(...all.map((p) => p[0])) + CARD.w - left;
    const high = Math.max(...all.map((p) => p[1])) + CARD.h - top;
    zoom = Math.max(0.2, Math.min(1, (w - 48) / wide, (h - 48) / high));
    pan = [24 - left * zoom, 24 - top * zoom];
  }

  onMount(showAll);

  /** A card reached by Tab comes into view. */
  function reveal(page: string) {
    const [w, h] = [surface?.clientWidth ?? 0, surface?.clientHeight ?? 0];
    if (!w || !h) return;
    const [x, y] = [pan[0] + places[page][0] * zoom, pan[1] + places[page][1] * zoom];
    const shift = (at: number, size: number, room: number) => (at < 0 ? 24 - at : at + size > room ? room - 24 - size - at : 0);
    pan = [pan[0] + shift(x, CARD.w * zoom, w), pan[1] + shift(y, CARD.h * zoom, h)];
  }

  function nudge(e: KeyboardEvent, page: string) {
    if (e.key === "Enter") {
      e.preventDefault();
      store.open(page);
      return;
    }
    const by = NUDGE[e.key];
    if (!by) return;
    e.preventDefault();
    store.change(moveCard(doc, page, [places[page][0] + by[0], places[page][1] + by[1]]), e.repeat);
  }

  function grab(e: PointerEvent, page: string) {
    if (e.button !== 0) return;
    e.preventDefault();
    store.open(page);
    note = picked = "";
    drag = { kind: "card", page, x: e.clientX, y: e.clientY, from: places[page] };
    (e.currentTarget as HTMLElement).focus({ preventScroll: true });
  }

  function grabSurface(e: PointerEvent) {
    if (e.button !== 0 || (e.target as Element).closest(".card, path")) return;
    e.preventDefault();
    note = picked = "";
    drag = { kind: "pan", x: e.clientX, y: e.clientY, from: pan };
  }

  function move(e: PointerEvent) {
    if (!drag) return;
    // The button was let go where no event reached us.
    if (!(e.buttons & 1)) return void (drag = undefined);
    if (drag.kind === "link") {
      if (!drag.to && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) <= 3) return;
      const over = cardUnder(e);
      const ok = over === drag.over ? drag.ok : !!over && (drag.slot === SCREEN || ["linked", "noBack"].includes(link(doc, drag.page, drag.slot, over, "").result));
      return void (drag = { ...drag, to: inWorld(e), over, ok });
    }
    if (drag.kind === "start" || drag.kind === "end") {
      if (!drag.at && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) <= 3) return;
      const at = inWorld(e);
      if (drag.kind === "start") return void (drag = { ...drag, at, snap: nearestKey(at, drag) });
      const over = cardUnder(e);
      const ok = over === drag.over ? drag.ok : !!over && (drag.id === "clock" ? over !== drag.from : retarget(doc, drag.page, drag.slot, drag.from, over, "").result !== "none");
      return void (drag = { ...drag, at, over, ok });
    }
    const [dx, dy] = [e.clientX - drag.x, e.clientY - drag.y];
    if (drag.kind === "pan") pan = [drag.from[0] + dx, drag.from[1] + dy];
    else if (drag.to || Math.hypot(dx, dy) > 3) drag = { ...drag, to: [drag.from[0] + dx / zoom, drag.from[1] + dy / zoom] };
  }

  function release(e: PointerEvent) {
    const over = cardUnder(e);
    if ((drag?.kind === "start" || drag?.kind === "end") && !drag.at) picked = drag.id;
    else if (drag?.kind === "start" && drag.snap) {
      const moved = moveLink(kept(), drag, drag.snap);
      if (moved.result === "moved") store.change(moved.doc);
    } else if (drag?.kind === "end" && over && drag.ok) {
      if (drag.id === "clock") store.change(setClock(kept(), over));
      else {
        const made = retarget(kept(), drag.page, drag.slot, drag.from, over, t("backKey"));
        if (made.result !== "none") store.change(made.doc);
        if (made.result === "noBack") note = t("linkNoBack", doc.pages[over].name);
      }
    } else if (drag?.kind === "link" && drag.to && drag.slot === SCREEN && over) store.change(setClock(kept(), over));
    else if (drag?.kind === "link" && !drag.to) onpick(drag.page, drag.slot);
    else if (drag?.kind === "link" && over) {
      const made = link(kept(), drag.page, drag.slot, over, t("backKey"));
      if (made.result === "used") note = t("linkUsed");
      else if (made.result !== "none") store.change(made.doc);
      if (made.result === "noBack") note = t("linkNoBack", doc.pages[over].name);
    }
    if (drag?.kind === "card" && drag.to && String(drag.to.map(Math.round)) !== String(drag.from)) store.change(moveCard(doc, drag.page, drag.to));
    drag = undefined;
  }

  function wheel(e: WheelEvent) {
    e.preventDefault();
    const box = surface!.getBoundingClientRect();
    zoomTo(zoom * (e.deltaY < 0 ? 1.1 : 1 / 1.1), e.clientX - box.left, e.clientY - box.top);
  }
</script>

<svelte:window onpointerdown={elsewhere} onpointermove={move} onpointerup={release} onpointercancel={() => (drag = undefined)} onblur={() => (drag = undefined)} />

<div class="board">
  <div class="toolbar">
    <span class="grow"></span>
    <button type="button" class="secondary tool" id="arrange" onclick={() => store.change(arrange(doc))}>{t("arrange")}</button>
    <button type="button" class="secondary icon" id="zoom-out" aria-label={t("zoomOut")} title={t("zoomOut")} onclick={() => zoomTo(zoom / 1.2)}>−</button>
    <button type="button" class="secondary icon" id="zoom-in" aria-label={t("zoomIn")} title={t("zoomIn")} onclick={() => zoomTo(zoom * 1.2)}>+</button>
    <button type="button" class="secondary tool" id="zoom-all" onclick={showAll}>{t("zoomAll")}</button>
    {@render tail()}
  </div>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="surface" bind:this={surface} onpointerdown={grabSurface} onwheel={wheel}>
    <div class="world" style:transform="translate({pan[0]}px, {pan[1]}px) scale({zoom})">
      <svg class="lines" width="1" height="1" aria-hidden="true">
        {#each lines as l (l.id)}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <path class="hit" data-hit={l.id} d={l.d} onpointerdown={() => (picked = l.id)} onpointerenter={() => (pointed = l.id)} onpointerleave={() => (pointed = "")} />
        {/each}
      </svg>
      {#each Object.entries(doc.pages) as [id, page] (id)}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
        <div class="card" role="group" aria-label={page.name} data-card={id} class:selected={store.page === id} class:target={(drag?.kind === "link" || drag?.kind === "end") && drag.over === id && drag.ok}
          style:left="{places[id][0]}px" style:top="{places[id][1]}px"
          onclick={() => store.open(id)}
          onpointerenter={() => (pointed = id)} onpointerleave={() => (pointed = "")} onfocusin={() => (pointed = id)} onfocusout={() => (pointed = "")}>
          <div class="head">
            <button type="button" class="card-name" onpointerdown={(e) => grab(e, id)} onkeydown={(e) => nudge(e, id)} onfocus={() => drag || reveal(id)}>{page.name || id.slice(0, 8)}</button>
            {#if id === doc.start_page}<span class="tag">{t("startTag")}</span>{/if}
          </div>
          <div class="minis">
            {#each SLOTS as slot (slot)}
              {@const k = page.keys[slot]}
              {@const drawn = action(k?.action ?? "")?.drawn}
              {@const picture = drawn?.icon ?? icons[k?.icons?.[0] ?? ""]}
              {@const label = k ? drawn?.title || k.title || action(k.action)?.name || k.action.split(".").pop()! : t("emptyKey")}
              <span class="mini" class:empty={!k} class:picked={store.page === id && selected === slot} class:snap={drag?.kind === "start" && drag.snap?.page === id && drag.snap.slot === slot} data-key={slot} role="img" aria-label={label} title={label} onpointerdown={(e) => grabKey(e, id, slot)}>
                {#if k}{#if picture}<img src={picture} alt="" draggable="false" />{:else}{label.slice(0, 2)}{/if}{/if}
              </span>
            {/each}
            {#if id === doc.start_page}
              <span class="mini clock" class:picked={store.page === id && selected === SCREEN} data-key={SCREEN} role="img" aria-label={t("clock")} title={t("clock")} onpointerdown={(e) => grabKey(e, id, SCREEN)}>{t("clock")}</span>
            {/if}
          </div>
        </div>
      {/each}
      <!-- Over the cards: the lines and which key each starts at. Presses go through to what is below. -->
      <svg class="lines dots" width="1" height="1" aria-hidden="true">
        {#each lines as l (l.id)}
          {@const moving = (drag?.kind === "start" || drag?.kind === "end") && drag.id === l.id && !!drag.at}
          <g class:near={near(l) || picked === l.id} class:dim={moving || (anyNear && !near(l))} style:color={l.colour}>
            <path class="line" data-link={l.id} d={l.d} />
            <circle class="grip" class:fixed={!l.own} data-start={l.id} cx={dotAt(l.page, l.slot)[0]} cy={dotAt(l.page, l.slot)[1]} r="5" onpointerdown={(e) => (l.own ? grabDot(e, l, false) : (picked = l.id))} />
            <circle class="grip" data-end={l.id} cx={endAt(l.to)[0]} cy={endAt(l.to)[1]} r="5" onpointerdown={(e) => grabDot(e, l, true)} />
          </g>
        {/each}
        {#if drag?.kind === "link" && drag.to}<path class="dragging" d={curve(dotAt(drag.page, drag.slot), drag.to)} />{/if}
        {#if drag?.kind === "start" && drag.at}
          {@const from = drag.snap ? dotAt(drag.snap.page, drag.snap.slot) : drag.at}
          <path class="dragging" d={curve(from, endAt(drag.to))} />
          {#if drag.snap}<circle class="docked" cx={from[0]} cy={from[1]} r="7" />{/if}
        {/if}
        {#if drag?.kind === "end" && drag.at}
          {@const to = drag.over && drag.ok ? endAt(drag.over) : drag.at}
          <path class="dragging" d={curve(dotAt(drag.page, drag.slot), to)} />
        {/if}
      </svg>
      {#if chosen}
        {@const from = dotAt(chosen.page, chosen.slot)}
        <button type="button" class="secondary tool" id="unlink" style:left="{(from[0] + places[chosen.to][0]) / 2}px" style:top="{(from[1] + places[chosen.to][1] + 18) / 2}px"
          onpointerdown={(e) => e.stopPropagation()} onclick={unlink}>{t("unlink")}</button>
      {/if}
    </div>
  </div>
  <p class="hint refused" role="status" id="canvas-note">{note}</p>
  {@render foot()}
  <p class="hint" id="canvas-hint">{t("canvasHint")}</p>
</div>
