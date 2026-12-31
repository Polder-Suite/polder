import { element } from './page';

/** Parts that belong to another link in the bar. */
const PART_OF: Record<string, string> = { incidents: 'oncall' };

/** The bar with the products: shown below the top, with the part you are at marked. */
export function startBar() {
  const bar = element('bar');
  const links = [...bar.querySelectorAll('a')];
  const parts = [...document.querySelectorAll('.hero, .pr article, main > section:not(.hero, .pr)')];
  let frame = 0;

  const update = () => {
    frame = 0;
    const middle = window.innerHeight / 2;
    const current = parts.filter((part) => part.getBoundingClientRect().top <= middle).pop() ?? parts[0];
    bar.toggleAttribute('inert', current === parts[0]);
    const id = current ? (PART_OF[current.id] ?? current.id) : '';
    for (const link of links) {
      if (link.hash === `#${id}`) link.setAttribute('aria-current', 'location');
      else link.removeAttribute('aria-current');
    }
  };
  const plan = () => {
    frame ||= requestAnimationFrame(update);
  };
  window.addEventListener('scroll', plan, { passive: true });
  window.addEventListener('resize', plan);
  update();
}

/**
 * Links within the page. A part nearby glides into view. For one further away the page fades over,
 * because scrolling there would play everything in between.
 */
export function startLinks(glideTo: (to: number) => boolean) {
  window.addEventListener('click', (event) => {
    if (event.defaultPrevented || event.button || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    const link = event.target instanceof Element ? event.target.closest<HTMLAnchorElement>('a[href^="#"]') : null;
    const part = link && document.getElementById(link.hash.slice(1));
    if (!part) return;
    event.preventDefault();

    const margin = parseFloat(getComputedStyle(part).scrollMarginTop) || 0;
    const to = part.id === 'top' ? 0 : part.getBoundingClientRect().top + window.scrollY - margin;
    if (window.location.hash !== link.hash) window.history.pushState(null, '', link.hash);
    // The Tab key goes on from here.
    part.tabIndex = -1;
    part.focus({ preventScroll: true });

    if (glideTo(to)) return;
    const jump = () => window.scrollTo({ top: to, behavior: 'instant' });
    const isCalm = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    if (document.startViewTransition && !isCalm) document.startViewTransition(jump);
    else jump();
  });
}
