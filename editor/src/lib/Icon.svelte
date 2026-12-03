<script lang="ts">
  // Lucide-style strokes; decorative, the text says the state.
  let { name }: { name: string } = $props();
</script>

<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width={name === "ok" ? 2.5 : 2} stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  {#if name === "ok"}<path d="M20 6 9 17l-5-5" />
  {:else if name === "wait"}<circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" />
  {:else if name === "bad"}<circle cx="12" cy="12" r="9" /><path d="M12 7.5v5.5M12 16.5v.01" />
  {:else}<circle cx="12" cy="12" r="9" /><path d="M8 12h8" />{/if}
</svg>
