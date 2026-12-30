import { useCallback, useEffect, useRef, useState } from 'react';

export interface Data<T> {
  data: T | undefined;
  /** The last load failed. `data` keeps the value from before. */
  error: unknown;
  /** True until there is data or an error. A refresh does not set it. */
  loading: boolean;
  refetch: () => Promise<void>;
}

interface State<T> {
  key: string | null;
  data?: T;
  error?: unknown;
}

/**
 * Loads data and keeps it under `key`, which must change when what is loaded changes.
 * With `pollMs` it loads again after that time, but not while the tab is hidden.
 */
export function useData<T>(
  key: string | null,
  load: (signal: AbortSignal) => Promise<T>,
  options: { pollMs?: number } = {},
): Data<T> {
  const { pollMs } = options;
  const [state, setState] = useState<State<T>>({ key });
  const loader = useRef(load);
  loader.current = load;
  const run = useRef<() => Promise<void>>(() => Promise.resolve());

  useEffect(() => {
    if (key === null) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let controller: AbortController | undefined;

    async function once() {
      clearTimeout(timer);
      controller?.abort();
      const mine = (controller = new AbortController());
      try {
        const data = await loader.current(mine.signal);
        if (mine.signal.aborted) return;
        setState({ key, data });
      } catch (error) {
        if (mine.signal.aborted) return;
        setState((old) => ({ key, data: old.key === key ? old.data : undefined, error }));
      }
      if (pollMs && !stopped && !document.hidden) timer = setTimeout(once, pollMs);
    }

    function onVisibility() {
      if (document.hidden) clearTimeout(timer);
      else void once();
    }

    run.current = once;
    void once();
    if (pollMs) document.addEventListener('visibilitychange', onVisibility);
    return () => {
      stopped = true;
      clearTimeout(timer);
      controller?.abort();
      document.removeEventListener('visibilitychange', onVisibility);
      run.current = () => Promise.resolve();
    };
  }, [key, pollMs]);

  const refetch = useCallback(() => run.current(), []);
  const current = state.key === key ? state : { key };
  return {
    data: current.data,
    error: current.error,
    loading: key !== null && current.data === undefined && current.error === undefined,
    refetch,
  };
}
