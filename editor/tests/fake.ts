import { vi } from "vitest";

export type Call = { method: string; path: string; body: any };
type Handler = (c: Call) => unknown;

/** A fake service: answers by "METHOD path"; a handler may return [status, data] or a promise. */
export function service(routes: Record<string, Handler | unknown>) {
  const calls: Call[] = [];
  const state = { down: false };
  vi.stubGlobal("fetch", async (path: string, o: RequestInit) => {
    const call = { method: o.method ?? "GET", path, body: o.body ? JSON.parse(String(o.body)) : undefined };
    calls.push(call);
    if (state.down) throw new TypeError("connection refused");
    const route = routes[`${call.method} ${path}`];
    if (route === undefined) return { status: 404, json: async () => ({ error: "not found" }) };
    let r: any = await (typeof route === "function" ? (route as Handler)(call) : route);
    const [status, data] = Array.isArray(r) && typeof r[0] === "number" ? r : [200, r];
    return { status, json: async () => structuredClone(data) };
  });
  return { calls, state, routes, posts: (path: string) => calls.filter((c) => c.method !== "GET" && c.path === path) };
}

export function status(over: Record<string, any> = {}) {
  return {
    status: {
      profile: "My Deck", profile_source: "ulanzi", pages: 7, ulanzi_running: false, deck: { state: "ok" }, firmware: "5.3.6",
      obs: { state: "off" }, discord: { state: "off" }, twitch: { state: "off" }, setup_pending: true, ...over.status,
    },
    profile: { discord_keys: 3, obs_keys: 2, clip_key: true, folders: ["Dashboard", "System"], ...over.profile },
    autostart: false,
    detailed_log: false,
    language: "de",
    config: { clock_folder: "Dashboard", discord_output_devices: [], twitch_client_id: "", ...over.config },
    ...over.top,
  };
}
