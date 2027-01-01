/** How wide pages are shown. A choice of the reader, which this browser keeps, for all pages. */
import { useSyncExternalStore } from 'react';
import { store } from './data';

const KEY = 'polder-docs.width';
const listeners = new Set<() => void>();
/** Also for a browser that refuses to store it. The choice then lasts until a reload. */
let picked: boolean | undefined;

const isWide = () => picked ?? store.get(KEY) === 'wide';

function subscribe(listener: () => void) {
  const changedElsewhere = (event: StorageEvent) => {
    if (event.key !== KEY && event.key !== null) return;
    picked = undefined;
    listener();
  };
  listeners.add(listener);
  window.addEventListener('storage', changedElsewhere);
  return () => {
    listeners.delete(listener);
    window.removeEventListener('storage', changedElsewhere);
  };
}

export function useWidth() {
  const wide = useSyncExternalStore(subscribe, isWide);
  function toggle() {
    const next = !isWide();
    store.set(KEY, next ? 'wide' : 'narrow');
    // Only needed when it could not be stored.
    picked = store.get(KEY) === null ? next : undefined;
    listeners.forEach((listener) => listener());
  }
  return { wide, toggle, label: wide ? 'Make page narrow' : 'Make page wide' };
}
