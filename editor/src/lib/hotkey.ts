// A key press as the text deckd's hotkey keys store ("Win+Shift+S"); only keys `parse_hotkey` can send.
const NAMED: Record<string, string> = { Tab: "Tab", Enter: "Enter", Escape: "Esc", Space: "Space", Period: ".", Comma: ",", Minus: "-" };

function keyName(code: string): string | null {
  const letter = /^(?:Key([A-Z])|Digit([0-9]))$/.exec(code);
  if (letter) return letter[1] ?? letter[2];
  const f = /^F([0-9]+)$/.exec(code);
  if (f) return +f[1] >= 1 && +f[1] <= 24 ? code : null;
  return NAMED[code] ?? null;
}

export function hotkeyText(e: KeyboardEvent): string | null {
  const key = keyName(e.code);
  if (!key) return null;
  return [e.metaKey && "Win", e.ctrlKey && "Ctrl", e.shiftKey && "Shift", e.altKey && "Alt", key].filter(Boolean).join("+");
}
