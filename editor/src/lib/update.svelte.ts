// The update offer: shared by the popup (App) and the "Update" step of the setup page.
import { api } from "./api.svelte";
import { t } from "./i18n";

type Job = { running: boolean; done: number; total: number; speed: number; installed: string | null; error: string | null };
const blank = () => ({ current: "", latest: null as string | null, check: true, later: "", busy: false, restarting: false, st: { bad: false, text: "" }, job: null as Job | null });
export const up = $state(blank());
export const resetUpdate = () => Object.assign(up, blank());
const mb = (n: number) => (n / 1048576).toFixed(1);

/** The popup: a newer version, checking is on, and it was not postponed. */
export const offered = () => up.check && !!up.latest && up.latest !== up.later;

function take(d: any) {
  Object.assign(up, { current: d.current, latest: d.latest ?? null, check: d.check !== false, later: d.later ?? "" });
}

/** What deckd found so far (its own check runs in the background). */
export async function refresh() {
  const r = await api("GET", "/api/update");
  if (r.status !== 200) return;
  take(r.data);
  // A download started before the window was reopened.
  const p = await api("GET", "/api/update/progress");
  if (p.data.running || p.data.installed) await lookJob();
}

/** One look at the download; the restart is asked for once it is in place. */
export async function lookJob() {
  const r = await api("GET", "/api/update/progress");
  // A failed look during a download is tried again.
  if (r.status !== 200) return void (up.job = up.job && { ...up.job });
  const p = r.data;
  if (p.running) {
    up.job = p;
    up.st = { bad: false, text: p.total ? t("updateProgress", Math.floor((100 * p.done) / p.total), mb(p.done), mb(p.total), mb(p.speed)) : t("updateLoading") };
    return;
  }
  up.job = null;
  if (p.error) up.st = { bad: true, text: t("problem", p.error) };
  if (p.installed) {
    const f = await api("POST", "/api/update/finish", {});
    up.restarting = f.status === 200;
    up.st = up.restarting ? { bad: false, text: t("updateRestarting", p.installed) } : { bad: true, text: t("problem", f.data.error || f.status) };
  }
}

export async function run(job: () => Promise<void>) {
  up.busy = true;
  try {
    await job();
  } catch { /* the banner says the service is gone */ }
  up.busy = false;
}

export const look = () => run(async () => {
  const r = await api("POST", "/api/update/check", {});
  up.latest = r.status === 200 ? r.data.latest : null;
  if (r.status !== 200) up.st = { bad: true, text: t("problem", r.data.error || r.status) };
  else up.st = { bad: false, text: up.latest ? t("updateFound", up.latest) : t("upToDate") };
});

export const install = () => run(async () => {
  up.st = { bad: false, text: t("updateLoading") };
  const r = await api("POST", "/api/update/install", {});
  if (r.status !== 200) return void (up.st = { bad: true, text: t("problem", r.data.error || r.status) });
  await lookJob();
});

/** "Later": this version is not offered again. */
export const postpone = () => run(async () => {
  const r = await api("POST", "/api/update/later", {});
  if (r.status === 200) take(r.data);
});

export const setCheck = (check: boolean) => run(async () => {
  const r = await api("POST", "/api/update/setting", { check });
  if (r.status === 200) take(r.data);
});
