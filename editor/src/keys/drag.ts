/** An icon dragged from the picker onto a state of the key. */
export const ICON = "application/x-deckd-icon";
export type Dragged = { online: boolean; body: object };
export const iconPath = (d: Dragged) => (d.online ? "/api/editor/online-icon" : "/api/editor/icon");

// What is dragged stays in here: drag data can come from any other page or program, so only its type is looked at.
let held: Dragged | undefined;
export function startDrag(e: DragEvent, dragged: Dragged) {
  held = dragged;
  e.dataTransfer?.setData(ICON, "1");
}
export const endDrag = () => (held = undefined);
/** One drop per drag: nothing stays behind for a later one. */
export function dragged(e: DragEvent) {
  if (!e.dataTransfer?.types.includes(ICON)) return;
  const icon = held;
  held = undefined;
  return icon;
}
