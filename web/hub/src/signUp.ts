export const SIGN_UP_PATH = '/sign-up';

/** Pages that a product sent someone to, which they must still reach after signing up. */
const KEPT = ['/authorize', '/connect'];
const STORED = 'polder.hub.workspace';

export function signUpLink(path: string, search: URLSearchParams): string {
  if (!KEPT.includes(path)) return SIGN_UP_PATH;
  return `${SIGN_UP_PATH}?${new URLSearchParams({ next: `${path}?${search}` })}`;
}

/** Where to go after `/sign-up`. Never anywhere but the pages above, so a link cannot send people elsewhere. */
export function pageAfter(search: URLSearchParams): string {
  const next = search.get('next') ?? '';
  return KEPT.some((path) => next.startsWith(`${path}?`)) ? next : '/';
}

// Storage can be turned off or full. Then nothing is remembered.
export function rememberedWorkspace(): string {
  try {
    return window.localStorage.getItem(STORED) ?? '';
  } catch {
    return '';
  }
}

export function rememberWorkspace(name: string) {
  try {
    if (name) window.localStorage.setItem(STORED, name);
  } catch {
    // Not remembered.
  }
}
