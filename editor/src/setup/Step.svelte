<script lang="ts">
  // One section of the setup: its badge shows the number while open and a check mark when done.
  import type { Snippet } from "svelte";
  import Icon from "../lib/Icon.svelte";
  let { id, n, state = "todo", hidden = false, extra = false, children }:
    { id: string; n: string; state?: string; hidden?: boolean; extra?: boolean; children: Snippet } = $props();
</script>

<section class="step" class:extra {id} data-state={state} {hidden}>
  <div class="badge">{#if state === "ok"}<Icon name="ok" />{:else}{n}{/if}</div>
  <div>{@render children()}</div>
</section>
