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

const EUROS_PER_PERSON = 2;
const MINIMUM_EUROS = 10;

/** What hosting costs a month, in euros. */
export function monthlyPrice(people: number): number {
  return Math.max(MINIMUM_EUROS, people * EUROS_PER_PERSON);
}

/** The price slider. */
export function startPrice() {
  const people = element<HTMLInputElement>('n');
  const show = () => {
    element('sum').textContent = `${people.value} people: €${monthlyPrice(Number(people.value))} a month`;
  };
  people.addEventListener('input', show);
  show();
}
