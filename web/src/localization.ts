export type MailboxLocale = {
  lang: string;
  dir: "ltr" | "rtl";
  format: string;
  allInboxes: string;
  outdated: boolean;
  t: (key: string, values?: Record<string, string | number>) => string;
  number: (value: number) => string;
  matches: (response: Response) => boolean;
  check: () => void;
  watch: (refresh: () => void, busy: () => boolean, warn: (message: string) => void) => () => void;
};

declare global {
  var plurimailLocale: MailboxLocale | undefined;
}
