// Taloplex's API, as an app's page (`taloplex.store.get("seen")`) and `config.ts` (by import) share it. A new call goes
// here first; who has which: docs/ai/taloplex-api.md. `config.ts` has only `Failure` of it yet.

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

/** What a call that fails throws. Go by `code`: the words change. */
export type Failure = Error & {
  code:
    | "bad_input" // Not as the call takes it: a key that is empty or over 200 bytes of UTF-8, a value that holds itself, an event there is none of.
    | "too_big" // A value over 1 MB as JSON, or 16 MB kept in all.
    | "unavailable" // It could not be read or written now.
    | "failed" // `shell.cmd` alone, in `config.ts`: the line did not run, or ended with another exit code.
    | "timeout"; // `shell.cmd` alone: it took too long.
};

/** Keeps JSON from one run to the next. */
export type Store = {
  /** null: nothing is kept there. */
  get(key: string): Promise<Json>;
  /** null or undefined takes the key out. */
  set(key: string, value: Json | undefined): Promise<void>;
};

/** The page's global `taloplex`, in an app. */
export type App = {
  /** Call it once the page has drawn. */
  ready(): Promise<void>;
  store: Store;
  theme: { readonly kind: "light" | "dark" };
  /** Hears another theme (the CSS variables have changed by then), until the function it gives is called. */
  on(name: "theme", heard: () => void): () => void;
};
