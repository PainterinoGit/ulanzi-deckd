export type Drafts = {
  discordId: string;
  /** Undefined until the first status answer filled them. */
  twitchId?: string;
  devices: { name: string; selected: boolean }[];
  discordLoggedIn: boolean;
};
