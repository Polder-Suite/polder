/** A small router on the History API. */
import {
  useSyncExternalStore,
  type AnchorHTMLAttributes,
  type MouseEvent,
  type ReactNode,
} from 'react';
import { appPath, isAppLink, withBase } from './base';

const CHANGE = 'pl:navigate';

function subscribe(onChange: () => void) {
  window.addEventListener('popstate', onChange);
  window.addEventListener(CHANGE, onChange);
  return () => {
    window.removeEventListener('popstate', onChange);
    window.removeEventListener(CHANGE, onChange);
  };
}

/** Goes to an app path. A path of another program on the server is loaded from it. */
export function navigate(to: string, options: { replace?: boolean } = {}) {
  if (to.startsWith('/') && !isAppLink(to)) {
    window.location[options.replace ? 'replace' : 'assign'](to);
    return;
  }
  window.history[options.replace ? 'replaceState' : 'pushState'](null, '', withBase(to));
  window.dispatchEvent(new Event(CHANGE));
}

/** The app path of the page, without the path of the product. */
export function usePath(): string {
  return useSyncExternalStore(subscribe, () => appPath(window.location.pathname) ?? window.location.pathname);
}

/** The values after the question mark, for filters. Change them with `navigate`. */
export function useSearch(): URLSearchParams {
  return new URLSearchParams(useSyncExternalStore(subscribe, () => window.location.search));
}

/** `href` is an app path, or a full address that is loaded as usual. */
export type LinkProps = AnchorHTMLAttributes<HTMLAnchorElement> & { href: string };

export function Link({ href, onClick, ...rest }: LinkProps) {
  function follow(event: MouseEvent<HTMLAnchorElement>) {
    onClick?.(event);
    const elsewhere = event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey;
    if (event.defaultPrevented || elsewhere || rest.target || !isAppLink(href)) return;
    event.preventDefault();
    navigate(href);
  }
  return <a href={withBase(href)} onClick={follow} {...rest} />;
}

export type Params = Record<string, string>;

export interface Route {
  /** Such as `/alerts/:id`. */
  path: string;
  render: (params: Params) => ReactNode;
  /** Where to go when another workspace is chosen, for the page of one thing. */
  leave?: string;
}

export function matchPath(pattern: string, path: string): Params | null {
  const wanted = pattern.split('/').filter(Boolean);
  const given = path.split('/').filter(Boolean);
  if (wanted.length !== given.length) return null;
  const params: Params = {};
  for (const [index, part] of wanted.entries()) {
    const value = given[index]!;
    if (part.startsWith(':')) {
      try {
        params[part.slice(1)] = decodeURIComponent(value);
      } catch {
        return null;
      }
    } else if (part !== value) {
      return null;
    }
  }
  return params;
}
