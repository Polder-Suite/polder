import { useEffect, type RefObject } from 'react';

/**
 * Closes a menu on Escape, and when someone clicks or moves the focus outside it.
 * `menu` holds the button too. After Escape the focus goes back to the button.
 */
export function useDismiss(
  open: boolean,
  close: () => void,
  menu: RefObject<HTMLElement | null>,
  button: RefObject<HTMLElement | null>,
) {
  useEffect(() => {
    if (!open) return;
    function onEvent(event: Event) {
      if (event instanceof KeyboardEvent) {
        if (event.key !== 'Escape') return;
        button.current?.focus();
      } else if (menu.current?.contains(event.target as Node)) {
        return;
      }
      close();
    }
    const events = ['keydown', 'pointerdown', 'focusin'];
    events.forEach((name) => document.addEventListener(name, onEvent));
    return () => events.forEach((name) => document.removeEventListener(name, onEvent));
  }, [open, close, menu, button]);
}
