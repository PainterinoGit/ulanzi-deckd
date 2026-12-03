<script lang="ts">
  // Status line: icon + text, never colour alone.
  import Icon from "./Icon.svelte";
  let { id = undefined, cls = "", text = "" }: { id?: string; cls?: "" | "ok" | "wait" | "bad"; text?: string } = $props();
</script>

<p class="st {text ? cls : ''}" {id} role="status">{#if text}<Icon name={cls || "off"} />{text}{/if}</p>
