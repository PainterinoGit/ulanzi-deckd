// Talking to the deckd service: every request carries the token of this window's address.

/** The token from the first address into this tab's storage, then out of the address bar and history. */
function takeToken(): string {
  const q = new URLSearchParams(location.search).get("t");
  if (q) {
    sessionStorage.setItem("deckd", q);
    history.replaceState(null, "", "/" + location.hash);
  }
  return sessionStorage.getItem("deckd") || "";
}

let token: string | undefined;
let failures = 0;

export const session = $state({ expired: false });

/** Open dialogs, kept across the redraw a change of language brings. */
export const ui = $state({ settings: false });

export function resetSession() {
  ui.settings = false;
  token = undefined;
  failures = 0;
  session.expired = false;
}

export type Reply = { status: number; data: any };

export async function api(method: string, path: string, body?: unknown): Promise<Reply> {
  token ??= takeToken();
  let r: Response;
  try {
    r = await fetch(path, {
      method, cache: "no-store",
      headers: { "X-Deckd-Token": token, ...(body ? { "Content-Type": "application/json" } : {}) },
      body: body ? JSON.stringify(body) : undefined,
    });
  } catch (e) {
    // Server gone (idle timeout, Done, restart): the port is closed, so there is no 403 to see.
    if (++failures >= 2) session.expired = true;
    throw e;
  }
  failures = 0;
  if (r.status === 403) {
    session.expired = true;
    throw new Error("expired");
  }
  return { status: r.status, data: await r.json().catch(() => ({})) };
}
