/**
 * The theme of the screens. Your profile in Polder Hub has it, so it is the same in every
 * product. This browser keeps it too, for the first paint and for before you sign in.
 */
import { useSyncExternalStore } from 'react';

export type Theme = 'system' | 'light' | 'dark';

const STORAGE_KEY = 'polder-theme';

const listeners = new Set<() => void>();
/** For a browser that refuses to store it. The theme then lasts until a reload. */
let unstored: Theme | undefined;
let picks = 0;

export function storedTheme(): Theme {
  try {
    const value = localStorage.getItem(STORAGE_KEY);
    return value === 'light' || value === 'dark' ? value : 'system';
  } catch {
    return unstored ?? 'system';
  }
}

export function applyTheme(theme: Theme = storedTheme()) {
  if (theme === 'system') delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
}

/** Shows this theme from now on in this browser. */
export function adoptTheme(theme: Theme) {
  try {
    localStorage.setItem(STORAGE_KEY, theme);
  } catch {
    unstored = theme;
  }
  applyTheme(theme);
  listeners.forEach((listener) => listener());
}

/** A choice of the person, as opposed to what the server says. */
export function pickTheme(theme: Theme) {
  picks += 1;
  adoptTheme(theme);
}

/**
 * For an answer of the server that takes a while. Call it before asking. What it returns
 * takes the theme of the answer, unless the person picked one in the meantime.
 */
export function expectTheme(): (theme: Theme | null | undefined) => void {
  const before = picks;
  return (theme) => {
    if (theme && picks === before) adoptTheme(theme);
  };
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useTheme(): Theme {
  return useSyncExternalStore(subscribe, storedTheme);
}
