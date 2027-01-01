import { cleanup, configure } from '@testing-library/react';
import { afterEach, vi } from 'vitest';

// A busy computer can take more than the usual second to show a screen.
configure({ asyncUtilTimeout: 5_000 });

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.useRealTimers();
  localStorage.clear();
  sessionStorage.clear();
  document.querySelector('meta[name="polder-base"]')?.remove();
  window.history.replaceState(null, '', '/');
});

// jsdom has no layout, and the editor measures where the cursor is.
if (typeof Range !== 'undefined') {
  const none = () => [] as unknown as DOMRectList;
  const zero = () => ({ top: 0, left: 0, bottom: 0, right: 0, width: 0, height: 0, x: 0, y: 0 }) as DOMRect;
  Range.prototype.getClientRects ??= none;
  Range.prototype.getBoundingClientRect ??= zero;
  (Text.prototype as unknown as Range).getClientRects ??= none;
  (Text.prototype as unknown as Range).getBoundingClientRect ??= zero;
  document.elementFromPoint ??= () => null;
}
