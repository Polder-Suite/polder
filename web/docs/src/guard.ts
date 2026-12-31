/**
 * Asks before unsaved text is left: on reload and on closing the tab, and also
 * on a change of page inside the app. The router has no hook for that, so this
 * stands in front of the History API while there is unsaved text.
 */
import { useEffect, useRef } from 'react';

const QUESTION = 'Leave this page? Your text is not saved. A draft stays in this browser.';

export function useLeaveGuard(unsaved: boolean) {
  const released = useRef(false);

  useEffect(() => {
    if (!unsaved) return;
    released.current = false;
    const { history } = window;
    const push = history.pushState;
    const replace = history.replaceState;
    const here = window.location.pathname;
    const address = window.location.href;

    const stay = (url: string | URL | null | undefined) =>
      !released.current &&
      url != null &&
      new URL(url, window.location.href).pathname !== here &&
      !window.confirm(QUESTION);

    history.pushState = function (data, title, url) {
      if (!stay(url)) push.call(this, data, title, url);
    };
    history.replaceState = function (data, title, url) {
      if (!stay(url)) replace.call(this, data, title, url);
    };
    function back(event: PopStateEvent) {
      if (!stay(window.location.href)) return;
      // Keeps the screens from following, and puts the address back.
      event.stopImmediatePropagation();
      push.call(history, null, '', address);
    }
    function unload(event: BeforeUnloadEvent) {
      if (released.current) return;
      event.preventDefault();
      event.returnValue = '';
    }
    window.addEventListener('popstate', back, { capture: true });
    window.addEventListener('beforeunload', unload);
    return () => {
      history.pushState = push;
      history.replaceState = replace;
      window.removeEventListener('popstate', back, { capture: true });
      window.removeEventListener('beforeunload', unload);
    };
  }, [unsaved]);

  /** For leaving on purpose, such as after saving. */
  return () => {
    released.current = true;
  };
}
