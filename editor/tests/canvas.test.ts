import { describe, expect, it } from "vitest";
import { arrange, layout, link, links, moveCard, unlink } from "../src/lib/canvas";
import { addFolder, BACK, FOLDER, pasteKey, SLOTS, type Doc } from "../src/lib/doc";
import { sample } from "./sample";

const folder = (doc: Doc, to: string) => ({ ...doc.pages.main.keys["0_0"], param: { ProfileUUID: to } });

describe("page canvas", () => {
  it("places by the folder tree and keeps what was saved", () => {
    expect(layout(sample())).toEqual({ main: [0, 0], sub: [232, 0] });
    const moved = moveCard(sample(), "sub", [300.6, 40]);
    expect(moved.pages.sub.at).toEqual([301, 40]);
    expect(moved.pages.main.at).toEqual([0, 0]);
    expect("at" in arrange(moved).pages.sub).toBe(false);
  });

  it("starts a new column after four cards and ends on cycles", () => {
    let d = sample();
    const made: string[] = ["sub"];
    for (const slot of ["2_0", "3_0", "4_0", "0_1"]) {
      const next = addFolder(d, "main", slot, slot);
      d = next.doc;
      made.push(next.page);
    }
    d = pasteKey(d, "sub", "1_0", folder(d, "main"));
    const at = layout(d);
    expect(at[made[3]]).toEqual([232, 522]);
    expect(at[made[4]]).toEqual([464, 0]);
  });

  it("puts pages nothing opens below the start page", () => {
    const d = sample();
    d.pages.lone = { name: "Lone", keys: {} };
    expect(layout(d).lone).toEqual([0, 174]);
  });

  it("moves a page without a place off a taken one", () => {
    const d = sample();
    d.pages.main.at = [232, 0];
    expect(layout(d).sub).toEqual([232, 174]);
  });

  it("draws only links that lead somewhere", () => {
    let d = pasteKey(sample(), "main", "2_2", folder(sample(), "sub"));
    d = pasteKey(d, "main", "2_0", folder(d, "gone"));
    expect(links(d)).toEqual([{ page: "main", slot: "0_0", to: "sub" }, { page: "main", slot: "2_2", to: "sub" }]);
  });

  it("draws a link a double or long press opens, once per key", () => {
    const d = sample();
    const to = { action: FOLDER, param: { ProfileUUID: "sub" } };
    d.pages.main.keys["1_0"] = { ...d.pages.main.keys["1_0"], double: to, long: to };
    expect(links(d)).toEqual([{ page: "main", slot: "0_0", to: "sub" }, { page: "main", slot: "1_0", to: "sub" }]);
  });

  it("removes only the extra behind its line, and the whole folder key behind a normal one", () => {
    const d = sample();
    d.pages.main.keys["1_0"] = { ...d.pages.main.keys["1_0"], long: { action: FOLDER, param: { ProfileUUID: "sub" } } };
    const x = unlink(d, "main", "1_0", "sub").pages.main.keys["1_0"];
    expect([x.title, "long" in x]).toEqual(["Pad", false]);
    expect(unlink(d, "main", "0_0", "sub").pages.main.keys["0_0"]).toBeUndefined();
  });

  it("links by the table", () => {
    const empty = link(sample(), "main", "2_2", "sub", "Back");
    expect(empty.result).toBe("linked");
    expect(empty.doc.pages.main.keys["2_2"]).toMatchObject({ action: FOLDER, title: "Sub", param: { ProfileUUID: "sub" } });
    const d = sample();
    expect(link(d, "main", "1_0", "sub", "Back")).toEqual({ doc: d, result: "used" });
    expect(link(d, "sub", "0_0", "main", "Back").result).toBe("used");
    expect(link(d, "main", "2_2", "main", "Back").result).toBe("none");
    expect(link(d, "main", "0_0", "sub", "Back").result).toBe("none");
  });

  it("adds a way back, retargets a folder key, says when the page is full", () => {
    const d = sample();
    d.pages.other = { name: "Other", keys: {} };
    const re = link(d, "main", "0_0", "other", "Zurück");
    expect(re.result).toBe("linked");
    expect(re.doc.pages.main.keys["0_0"]).toMatchObject({ title: "Sub", param: { ProfileUUID: "other" } });
    expect(re.doc.pages.other.keys["0_0"]).toMatchObject({ action: BACK, title: "Zurück" });
    expect(link(sample(), "sub", "1_0", "main", "Back").doc.pages.main.keys).toEqual({ ...sample().pages.main.keys });
    for (const slot of SLOTS) d.pages.other.keys[slot] = d.pages.main.keys["1_0"];
    const full = link(d, "main", "2_2", "other", "Back");
    expect(full.result).toBe("noBack");
    expect(full.doc.pages.main.keys["2_2"].param.ProfileUUID).toBe("other");
  });
});
