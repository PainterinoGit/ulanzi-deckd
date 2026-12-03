/** An icon dragged from the picker onto a state of the key. */
export const ICON = "application/x-deckd-icon";
export type Dragged = { online: boolean; body: object };
export const iconPath = (d: Dragged) => (d.online ? "/api/editor/online-icon" : "/api/editor/icon");
