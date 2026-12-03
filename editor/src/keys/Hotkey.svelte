<script lang="ts">
  import { hotkeyText } from "../lib/hotkey";
  import { t } from "../lib/i18n";
  let { id, value, onchange }: { id: string; value: string; onchange: (v: string) => void } = $props();
  let recording = $state(false);

  function press(e: KeyboardEvent) {
    if (!recording) return;
    e.preventDefault();
    e.stopPropagation();
    const text = hotkeyText(e);
    if (!text) return;
    recording = false;
    onchange(text);
  }
</script>

<input type="text" {id} value={value ?? ""} spellcheck="false" onchange={(e) => onchange(e.currentTarget.value.trim())} />
<div class="row">
  <button type="button" class="secondary" id="record-{id.slice(2)}" onclick={() => (recording = !recording)} onkeydown={press} onblur={() => (recording = false)}>{t(recording ? "recording" : "record")}</button>
</div>
<p class="hint">{t("recordHint")}</p>
