// The blocks an own mod is made of: what the editor shows and the values a new block starts with. The ranges are the
// ones deckd enforces; the service clamps whatever arrives.

export type Param = { key: string; label: string; min: number; max: number; step: number };
export type Kind = { label: string; params: Param[]; start: Record<string, unknown>; choice?: { key: string; label: string; options: [string, string][] } };

export const BLOCKS: Record<string, Kind> = {
  pitch: { label: "Tonhöhe", start: { semitones: 3, character: 1 }, params: [
    { key: "semitones", label: "Halbtöne", min: -12, max: 12, step: 0.5 },
    { key: "character", label: "Stimmcharakter (tief … klein)", min: 0.7, max: 1.5, step: 0.05 } ] },
  robot: { label: "Roboter", start: {}, params: [] },
  vocoder: { label: "Vocoder", start: {}, params: [] },
  echo: { label: "Echo", start: { time: 0.25, repeats: 0.4 }, params: [
    { key: "time", label: "Abstand (s)", min: 0.05, max: 0.8, step: 0.01 },
    { key: "repeats", label: "Wiederholungen", min: 0, max: 0.8, step: 0.05 } ] },
  reverb: { label: "Hall", start: { size: 1.5, mix: 0.3 }, params: [
    { key: "size", label: "Raumgröße (s)", min: 0.3, max: 4, step: 0.1 },
    { key: "mix", label: "Anteil", min: 0, max: 0.8, step: 0.05 } ] },
  filter: { label: "Filter", start: { kind: "band", freq: 1500 }, params: [{ key: "freq", label: "Frequenz (Hz)", min: 100, max: 8000, step: 50 }],
    choice: { key: "kind", label: "Art", options: [["low", "Tiefpass"], ["high", "Hochpass"], ["band", "Bandpass"]] } },
  drive: { label: "Verzerrung", start: { amount: 3 }, params: [{ key: "amount", label: "Stärke", min: 1, max: 8, step: 0.5 }] },
  wobble: { label: "Zittern", start: { speed: 5, depth: 0.002 }, params: [
    { key: "speed", label: "Tempo (Hz)", min: 0.5, max: 12, step: 0.5 },
    { key: "depth", label: "Tiefe", min: 0.0005, max: 0.006, step: 0.0005 } ] },
};

export const newBlock = (type: string) => ({ type, ...BLOCKS[type].start });
