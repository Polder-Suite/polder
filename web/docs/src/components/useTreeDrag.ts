/**
 * Dragging pages in the tree with the mouse. Touch scrolls the menu, so there, and with
 * the keyboard, a page is moved with Move in the menu of the page.
 */
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type RefObject } from 'react';
import type { TreeNode } from '../data';
import { spotAt, type Row, type Spot } from './drop';

const START_AFTER = 5;
const EDGE = 32;
const SCROLL_STEP = 8;

export function useTreeDrag({ list, items, onDrop }: {
  list: RefObject<HTMLElement | null>;
  items: TreeNode[];
  onDrop: (id: string, spot: Spot) => void;
}) {
  const [dragging, setDragging] = useState<{ id: string; spot: Spot | null } | null>(null);
  const latest = useRef({ items, onDrop });
  latest.current = { items, onDrop };
  const stop = useRef<() => void>(() => {});
  useEffect(() => () => stop.current(), []);

  function start(event: ReactPointerEvent, id: string) {
    if (event.button !== 0 || event.pointerType !== 'mouse') return;
    stop.current();
    const from = { x: event.clientX, y: event.clientY };
    let at = from;
    let active = false;
    let spot: Spot | null = null;
    let scrolling: ReturnType<typeof setInterval> | undefined;
    const scroller = list.current?.closest<HTMLElement>('.pl-side__scroll');

    function update() {
      if (!list.current) return;
      const area = (scroller ?? list.current).getBoundingClientRect();
      const inside = at.x >= area.left && at.x <= area.right && at.y >= area.top && at.y <= area.bottom;
      const rows: Row[] = [...list.current.querySelectorAll<HTMLElement>('[data-row]')].map((row) => {
        const { top, bottom, left } = row.getBoundingClientRect();
        return { id: row.dataset.row!, top, bottom, left };
      });
      spot = inside ? spotAt(latest.current.items, rows, id, at.x, at.y) : null;
      setDragging((old) =>
        old && old.spot?.id === spot?.id && old.spot?.where === spot?.where ? old : { id, spot },
      );
    }

    function scroll() {
      if (!scroller) return;
      const area = scroller.getBoundingClientRect();
      const step = at.y < area.top + EDGE ? -SCROLL_STEP : at.y > area.bottom - EDGE ? SCROLL_STEP : 0;
      if (step === 0) return;
      scroller.scrollTop += step;
      update();
    }

    function move(event: PointerEvent) {
      at = { x: event.clientX, y: event.clientY };
      if (!active) {
        if (Math.hypot(at.x - from.x, at.y - from.y) < START_AFTER) return;
        active = true;
        scrolling = setInterval(scroll, 30);
      }
      event.preventDefault();
      update();
    }

    function finish(drop: boolean) {
      clearInterval(scrolling);
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', cancel);
      window.removeEventListener('keydown', keydown, { capture: true });
      stop.current = () => {};
      if (!active) return;
      setDragging(null);
      if (drop && spot) latest.current.onDrop(id, spot);
    }

    function up(event: PointerEvent) {
      if (active) {
        at = { x: event.clientX, y: event.clientY };
        update();
        swallowClick();
      }
      finish(true);
    }
    const cancel = () => finish(false);
    function keydown(event: KeyboardEvent) {
      if (event.key !== 'Escape' || !active) return;
      event.stopPropagation();
      finish(false);
      // The button is still down, and letting go must not open the page.
      window.addEventListener('pointerup', swallowClick, { once: true });
    }

    window.addEventListener('pointermove', move, { passive: false });
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', cancel);
    window.addEventListener('keydown', keydown, { capture: true });
    stop.current = cancel;
  }

  return { dragging, start };
}

/** The click that ends a drag must not open a page. */
function swallowClick() {
  const swallow = (click: Event) => {
    click.preventDefault();
    click.stopPropagation();
  };
  window.addEventListener('click', swallow, { capture: true, once: true });
  setTimeout(() => window.removeEventListener('click', swallow, { capture: true }), 0);
}
