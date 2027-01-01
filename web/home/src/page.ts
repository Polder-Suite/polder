/** An element that `index.html` must have. */
export function element<T extends HTMLElement = HTMLElement>(id: string): T {
  const found = document.getElementById(id);
  if (!found) throw new Error(`index.html has no #${id}`);
  return found as T;
}

/** The GitHub links are hidden until there is an address. The first one takes the place of "See the prices". */
export function showGitHubLinks(address: string) {
  if (!address) return;
  for (const link of document.querySelectorAll<HTMLAnchorElement>('a.gh')) {
    link.href = address;
    link.hidden = false;
  }
  document.querySelector('.btn.alt')?.remove();
}

/** The button that starts your own copy is hidden until there is a template. */
export function showRailwayLink(address: string) {
  if (!address) return;
  const part = element('railway');
  part.querySelector('a')?.setAttribute('href', address);
  part.hidden = false;
}

/** Sign-up and sign-in are hidden until there is an address of a Polder Hub. */
export function showHubLinks(address: string) {
  const hub = address.replace(/\/+$/, '');
  if (!hub) return;
  for (const link of document.querySelectorAll<HTMLAnchorElement>('a[data-hub]')) {
    link.href = hub + link.dataset.hub;
    link.hidden = false;
  }
  // Creating an organisation takes over as the first button.
  for (const button of document.querySelectorAll('[data-second]')) button.classList.remove('main');
}
