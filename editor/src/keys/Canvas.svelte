<script lang="ts">
  import type { Snippet } from "svelte";
  import { arrange, CARD, layout, links, moveCard, type At } from "../lib/canvas";
  import { SLOTS, type Action } from "../lib/doc";
  import { t } from "../lib/i18n";
  import { icons, want } from "../lib/icons.svelte";
  import type { Store } from "../lib/store.svelte";

  let { store, catalog, onopen, lead, tail }: { store: Store; catalog: Action[]; onopen: (page: string) => void; lead: Snippet; tail: Snippet } = $props();

  const COLOURS = ["#22c55e", "#60a5fa", "#f59e0b", "#e879f9", "#2dd4bf", "#f87171"];
  const NUDGE: Record<string, At> = { ArrowLeft: [-10, 0], ArrowRight: [10, 0], ArrowUp: [0, -10], ArrowDown: [0, 10] };
  type Drag =
    | { kind: "card"; page: string; x: number; y: number; from: At; to?: At }
    | { kind: "pan"; x: number; y: number; from: At };

  let surface = $state<HTMLElement>();
  let pan = $state.raw<At>([24, 24]);
  let zoom = $state(1);
  let drag = $state.raw<Drag>();
  let pointed = $state("");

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
    return [places[page][0] + 26 + column * 36, places[page][1] + 52 + row * 36];
  };
  const curve = ([x1, y1]: At, [x2, y2]: At) => {
    const bend = Math.max(60, Math.abs(x2 - x1) / 2);
    return `M${x1} ${y1}C${x1 + bend} ${y1} ${x2 - bend} ${y2} ${x2} ${y2}`;
  };
  const lines = $derived(
    links(doc).map((l, i) => ({ ...l, id: `${l.page}:${l.slot}`, colour: COLOURS[i % COLOURS.length], d: curve(keyAt(l.page, l.slot), [places[l.to][0], places[l.to][1] + 18]) })),
  );
  /** Pointing at a card or line brings its lines forward. */
  const near = (l: { id: string; page: string; to: string }) => l.id === pointed || l.page === pointed || l.to === pointed;
  const anyNear = $derived(lines.some(near));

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
      onopen(page);
      return;
    }
    const by = NUDGE[e.key];
    if (!by) return;
    e.preventDefault();
    store.change(moveCard(doc, page, [places[page][0] + by[0], places[page][1] + by[1]]));
  }

  function grab(e: PointerEvent, page: string) {
    if (e.button !== 0) return;
    e.preventDefault();
    (e.currentTarget as HTMLElement).focus();
    store.open(page);
    drag = { kind: "card", page, x: e.clientX, y: e.clientY, from: places[page] };
  }

  function grabSurface(e: PointerEvent) {
    if (e.button !== 0 || (e.target as Element).closest(".card, path")) return;
    e.preventDefault();
    drag = { kind: "pan", x: e.clientX, y: e.clientY, from: pan };
  }

  function move(e: PointerEvent) {
    if (!drag) return;
    // The button was let go where no event reached us.
    if (!(e.buttons & 1)) return void (drag = undefined);
    const [dx, dy] = [e.clientX - drag.x, e.clientY - drag.y];
    if (drag.kind === "pan") pan = [drag.from[0] + dx, drag.from[1] + dy];
    else if (drag.to || Math.hypot(dx, dy) > 3) drag = { ...drag, to: [drag.from[0] + dx / zoom, drag.from[1] + dy / zoom] };
  }

  function release() {
    if (drag?.kind === "card" && drag.to) store.change(moveCard(doc, drag.page, drag.to));
    drag = undefined;
  }

  function wheel(e: WheelEvent) {
    e.preventDefault();
    const box = surface!.getBoundingClientRect();
    zoomTo(zoom * (e.deltaY < 0 ? 1.1 : 1 / 1.1), e.clientX - box.left, e.clientY - box.top);
  }
</script>

<svelte:window onpointermove={move} onpointerup={release} onpointercancel={() => (drag = undefined)} onblur={() => (drag = undefined)} />

<div class="board">
  <div class="toolbar">
    {@render lead()}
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
          <g class:near={near(l)} class:dim={anyNear && !near(l)} style:color={l.colour}>
            <path class="line" data-link={l.id} d={l.d} />
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <path class="hit" d={l.d} onpointerenter={() => (pointed = l.id)} onpointerleave={() => (pointed = "")} />
          </g>
        {/each}
      </svg>
      {#each Object.entries(doc.pages) as [id, page] (id)}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
        <div class="card" role="group" aria-label={page.name} data-card={id} class:selected={store.page === id}
          style:left="{places[id][0]}px" style:top="{places[id][1]}px"
          onclick={() => store.open(id)} ondblclick={() => onopen(id)}
          onpointerenter={() => (pointed = id)} onpointerleave={() => (pointed = "")} onfocusin={() => (pointed = id)} onfocusout={() => (pointed = "")}>
          <div class="head">
            <button type="button" class="card-name" onpointerdown={(e) => grab(e, id)} onkeydown={(e) => nudge(e, id)} onfocus={() => reveal(id)}>{page.name || id.slice(0, 8)}</button>
            {#if id === doc.start_page}<span class="tag">{t("startTag")}</span>{/if}
          </div>
          <div class="minis">
            {#each SLOTS as slot (slot)}
              {@const k = page.keys[slot]}
              {@const drawn = action(k?.action ?? "")?.drawn}
              {@const picture = drawn?.icon ?? icons[k?.icons?.[0] ?? ""]}
              {@const label = k ? drawn?.title || k.title || action(k.action)?.name || k.action.split(".").pop()! : t("emptyKey")}
              <span class="mini" class:empty={!k} data-key={slot} role="img" aria-label={label} title={label}>
                {#if k}{#if picture}<img src={picture} alt="" draggable="false" />{:else}{label.slice(0, 2)}{/if}{/if}
              </span>
            {/each}
          </div>
        </div>
      {/each}
      <!-- Over the cards: which key each line starts at. -->
      <svg class="lines dots" width="1" height="1" aria-hidden="true">
        {#each lines as l (l.id)}
          <circle class:dim={anyNear && !near(l)} style:color={l.colour} cx={keyAt(l.page, l.slot)[0] + 12} cy={keyAt(l.page, l.slot)[1] + 12} r="5" />
        {/each}
      </svg>
    </div>
  </div>
</div>
