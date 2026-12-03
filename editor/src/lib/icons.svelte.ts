// Profile icons as data addresses, fetched once each (their names are their content).
import { api } from "./api.svelte";

export const icons = $state<Record<string, string>>({});
const asked = new Set<string>();

export function resetIcons() {
  asked.clear();
  for (const k of Object.keys(icons)) delete icons[k];
}

export async function want(refs: string[]) {
  const missing = [...new Set(refs)].filter((r) => r && !asked.has(r));
  if (!missing.length) return;
  missing.forEach((r) => asked.add(r));
  try {
    Object.assign(icons, (await api("POST", "/api/editor/icon-data", { icons: missing })).data);
  } catch {
    missing.forEach((r) => asked.delete(r));
  }
}
