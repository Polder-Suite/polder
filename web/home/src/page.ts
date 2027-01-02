/** An element that `index.html` must have. */
export function element<T extends HTMLElement = HTMLElement>(id: string): T {
  const found = document.getElementById(id);
  if (!found) throw new Error(`index.html has no #${id}`);
  return found as T;
}

/** The GitHub links are hidden until there is an address. `data-path` is a place within the repository. */
export function showGitHubLinks(address: string) {
  if (!address) return;
  for (const link of document.querySelectorAll<HTMLAnchorElement>('a.gh')) {
    link.href = address + (link.dataset.path ?? '');
    link.hidden = false;
  }
}

/** The button that starts your own copy is hidden until there is a template. */
export function showRailwayLink(address: string) {
  if (!address) return;
  const link = element<HTMLAnchorElement>('railway');
  link.href = address;
  link.hidden = false;
}

/** Sign-up and sign-in are hidden until there is an address of a Polder Hub. */
export function showHubLinks(address: string) {
  const hub = address.replace(/\/+$/, '');
  if (!hub) return;
  for (const link of document.querySelectorAll<HTMLAnchorElement>('a[data-hub]')) {
    link.href = hub + link.dataset.hub;
    link.hidden = false;
  }
}
