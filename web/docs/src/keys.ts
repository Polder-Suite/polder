import type { KeyboardEvent } from 'react';

/** Ctrl+S, or Cmd+S, saves the form that the focus is in. */
export function saveKey(event: KeyboardEvent<HTMLFormElement>) {
  if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 's') return;
  event.preventDefault();
  // Not from a dialog, which is elsewhere in the document.
  if (event.currentTarget.contains(event.target as Node)) event.currentTarget.requestSubmit();
}
