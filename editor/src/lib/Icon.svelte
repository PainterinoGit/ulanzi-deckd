<script lang="ts">
  // Lucide-style strokes; decorative, the text or label next to them says what they mean.
  let { name }: { name: string } = $props();
  const PATHS: Record<string, string> = {
    ok: "M20 6 9 17l-5-5",
    wait: "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 7v5l3 2",
    bad: "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M12 7.5v5.5M12 16.5v.01",
    off: "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M8 12h8",
    undo: "M3 7v6h6M3 13a9 9 0 1 1 3 6.7",
    redo: "M21 7v6h-6M21 13a9 9 0 1 0-3 6.7",
    plus: "M12 5v14M5 12h14",
    trash: "M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3",
  };
</script>

<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width={name === "ok" ? 2.5 : 2} stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  <path d={PATHS[name] ?? PATHS.off} />
</svg>
