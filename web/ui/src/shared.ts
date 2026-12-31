/**
 * Data that more than one part of the screen shows, such as the menu and the page.
 * It is loaded once, and loads again after every change that this app sends.
 */
import { useCallback, useRef, useSyncExternalStore } from 'react';
import { onWrite } from './api';
import type { Data } from './useData';

interface Snapshot {
  data?: unknown;
  error?: unknown;
}

interface Reader {
  changed: () => void;
  load: (signal: AbortSignal) => Promise<unknown>;
  pollMs: number | undefined;
}

const EMPTY: Snapshot = {};
const entries = new Map<string, Shared>();
onWrite(() => entries.forEach((entry) => void entry.run()));

class Shared {
  snapshot = EMPTY;
  readers = new Set<Reader>();
  private waiting: (() => void)[] = [];
  private controller?: AbortController;
  private timer?: ReturnType<typeof setTimeout>;
  private justStarted = false;

  constructor() {
    document.addEventListener('visibilitychange', this.onVisibility);
  }

  /** Loads again. Ends when there is an answer, also one of a later try. */
  run = (): Promise<void> => {
    const done = new Promise<void>((resolve) => this.waiting.push(resolve));
    // Several readers that ask at the same moment get one request.
    if (!this.justStarted) {
      this.justStarted = true;
      queueMicrotask(() => (this.justStarted = false));
      void this.load();
    }
    return done;
  };

  stop() {
    clearTimeout(this.timer);
    this.controller?.abort();
    document.removeEventListener('visibilitychange', this.onVisibility);
    this.settle();
  }

  private onVisibility = () => {
    if (document.hidden) clearTimeout(this.timer);
    else void this.run();
  };

  private settle() {
    this.waiting.splice(0).forEach((resolve) => resolve());
  }

  private async load() {
    clearTimeout(this.timer);
    this.controller?.abort();
    const mine = (this.controller = new AbortController());
    const reader = [...this.readers].at(-1);
    if (!reader) return this.settle();
    try {
      const data = await reader.load(mine.signal);
      if (mine.signal.aborted) return;
      this.snapshot = { data };
    } catch (error) {
      if (mine.signal.aborted) return;
      this.snapshot = { data: this.snapshot.data, error };
    }
    this.readers.forEach((each) => each.changed());
    this.settle();
    const waits = [...this.readers].flatMap((each) => each.pollMs ?? []);
    if (waits.length && !document.hidden) this.timer = setTimeout(this.run, Math.min(...waits));
  }
}

/**
 * Like `useData`, but everyone on screen with the same `key` shares one load and one
 * poll. A key must stand for the same thing wherever it is used.
 */
export function useSharedData<T>(
  key: string | null,
  load: (signal: AbortSignal) => Promise<T>,
  options: { pollMs?: number } = {},
): Data<T> {
  const { pollMs } = options;
  const loader = useRef(load);
  loader.current = load;

  const subscribe = useCallback(
    (changed: () => void) => {
      if (key === null) return () => {};
      const entry = entries.get(key) ?? new Shared();
      entries.set(key, entry);
      const reader = { changed, load: (signal: AbortSignal) => loader.current(signal), pollMs };
      entry.readers.add(reader);
      // Someone new also wants it fresh. What is there already shows meanwhile.
      void entry.run();
      return () => {
        entry.readers.delete(reader);
        if (entry.readers.size > 0) return;
        entry.stop();
        entries.delete(key);
      };
    },
    [key, pollMs],
  );
  const snapshot = useSyncExternalStore(subscribe, () => (key === null ? EMPTY : (entries.get(key)?.snapshot ?? EMPTY)));
  const refetch = useCallback(async () => {
    if (key !== null) await entries.get(key)?.run();
  }, [key]);

  return {
    data: snapshot.data as T | undefined,
    error: snapshot.error,
    loading: key !== null && snapshot.data === undefined && snapshot.error === undefined,
    refetch,
  };
}
