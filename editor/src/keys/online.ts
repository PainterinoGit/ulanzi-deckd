export type OnlineSet = { id: string; name: string; licence: string; installed: boolean; running: boolean; done: number; total: number; error: string | null };
/** The pack download from a repository. */
export type Job = { running: boolean; bytes: number; error: string | null; added: string | null };
