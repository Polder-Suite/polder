/** Matches the scenes in `home.css`: below this size, or with less motion, the page scrolls as usual. */
const SCENES = '(min-width: 901px) and (min-height: 700px) and (prefers-reduced-motion: no-preference)';
const DURATION = 1100;
/** How long a wheel must be quiet before it counts as a new push, in milliseconds. */
const PAUSE = 160;

/** Where one scroll ends up, or undefined where the page scrolls freely. */
export function nextStop(stops: number[], y: number, direction: 1 | -1): number | undefined {
  // The browser rounds positions, so a stop can be a pixel off.
  if (direction > 0) return stops.find((stop) => stop > y + 2);
  const last = stops[stops.length - 1];
  if (last === undefined || y > last + 2) return undefined;
  return stops.filter((stop) => stop < y - 2).pop();
}

/** A touchpad keeps sending smaller and smaller steps after the fingers are gone. Those are not a new push. */
export function isNewPush({ gap, size, previous }: { gap: number; size: number; previous: number }): boolean {
  return gap > PAUSE || (size >= 30 && size >= previous);
}

function ease(t: number): number {
  return t < 0.5 ? 4 * t ** 3 : 1 - (2 - 2 * t) ** 3 / 2;
}

/**
 * One scroll at the top or between the products glides to the next one. Touch screens and the rest of the page scroll as usual.
 *
 * Returns a function that glides to a place if that is the next or the previous stop, and says whether it does.
 */
export function startGlide(): (to: number) => boolean {
  const scenes = window.matchMedia(SCENES);
  let frame = 0;
  let lastTime = -Infinity;
  let lastSize = 0;

  const stops = () => [
    0,
    ...[...document.querySelectorAll('.pr article, #connect')].map((part) => part.getBoundingClientRect().top + window.scrollY),
  ];
  const stop = () => {
    cancelAnimationFrame(frame);
    frame = 0;
  };
  const glide = (to: number) => {
    const from = window.scrollY;
    const start = performance.now();
    const step = (now: number) => {
      const t = Math.min(1, Math.max(0, now - start) / DURATION);
      window.scrollTo({ top: from + (to - from) * ease(t), behavior: 'instant' });
      frame = t < 1 ? requestAnimationFrame(step) : 0;
    };
    frame = requestAnimationFrame(step);
  };

  window.addEventListener(
    'wheel',
    (event) => {
      // With Ctrl it zooms.
      if (!scenes.matches || event.ctrlKey || Math.abs(event.deltaX) > Math.abs(event.deltaY)) return;
      const size = Math.abs(event.deltaY) * (event.deltaMode === WheelEvent.DOM_DELTA_PIXEL ? 1 : 40);
      if (!size) return;
      const isNew = isNewPush({ gap: event.timeStamp - lastTime, size, previous: lastSize });
      lastTime = event.timeStamp;
      lastSize = size;
      if (frame) {
        event.preventDefault();
        return;
      }
      const to = nextStop(stops(), window.scrollY, event.deltaY > 0 ? 1 : -1);
      if (to === undefined) return;
      event.preventDefault();
      if (isNew) glide(to);
    },
    { passive: false },
  );

  window.addEventListener('keydown', (event) => {
    const down = event.key === 'ArrowDown' || event.key === 'PageDown' || (event.key === ' ' && !event.shiftKey);
    const up = event.key === 'ArrowUp' || event.key === 'PageUp' || (event.key === ' ' && event.shiftKey);
    if (!scenes.matches || event.altKey || event.ctrlKey || event.metaKey || (!down && !up)) {
      stop();
      return;
    }
    // Keys on a control, such as the price slider, belong to that control.
    if (event.target instanceof Element && event.target.closest('input, button, summary')) return;
    const to = nextStop(stops(), window.scrollY, down ? 1 : -1);
    if (!frame && to === undefined) return;
    event.preventDefault();
    if (!frame && to !== undefined) glide(to);
  });

  // Whoever takes hold of the page, or follows a link, goes first.
  window.addEventListener('pointerdown', stop);
  window.addEventListener('click', stop);

  return (to) => {
    const y = window.scrollY;
    const isNear = ([1, -1] as const).some((direction) => Math.abs((nextStop(stops(), y, direction) ?? Infinity) - to) < 2);
    if (!scenes.matches || !isNear) return false;
    glide(to);
    return true;
  };
}
