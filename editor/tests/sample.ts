import type { Action, Doc } from "../src/lib/doc";

export function sample(): Doc {
  const font = { Align: "bottom", Size: 10, ShowTitle: true, Color: 16777215 };
  const key = (action: string, title: string, param: Record<string, unknown>, extra = {}) => ({ action, title, param, font: { ...font }, icons: [], ...extra });
  return {
    version: 1, name: "P", start_page: "main", brightness: 80, font,
    pages: {
      main: { name: "Main", keys: {
        "0_0": key("com.ulanzi.ulanzideck.page.folder", "Sub", { ProfileUUID: "sub" }),
        "1_0": key("com.ulanzi.ulanzideck.system.open", "Pad", { Path: "notepad" }, { colour: 7 }),
      } },
      sub: { name: "Sub", keys: { "0_0": key("com.ulanzi.ulanzideck.page.back", "Back", {}) } },
    },
    later: { keep: true },
  } as Doc;
}

export const action = (id: string, defaults: Record<string, unknown>, states: number, fields: any[] = []): Action =>
  ({ id, group: "system", name: { en: "Name en", de: "Name de" }, states, fields, defaults, example: defaults, display: false });

/** A fake profile file behind the service routes. */
export function profileFile(doc: Doc = sample()) {
  const file = { rev: "r1", doc, n: 1 };
  return {
    file,
    byHand(change: (d: Doc) => void) {
      change(file.doc);
      file.rev = "r" + ++file.n;
    },
    routes: {
      "GET /api/editor/profile": () => ({ source: "own", rev: file.rev, doc: file.doc }),
      "PUT /api/editor/profile": (c: any) => {
        if (c.body.rev !== file.rev) return [409, { rev: file.rev }];
        file.doc = c.body.doc;
        file.rev = "r" + ++file.n;
        return { rev: file.rev };
      },
      "POST /api/editor/icon-data": (c: any) => Object.fromEntries((c.body.icons ?? []).map((i: string) => [i, "data:image/png;base64,AA"])),
    },
  };
}
