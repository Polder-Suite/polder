/**
 * Dragging cards with pointer events, so that mouse, pen and touch work alike.
 * A column carries `data-column`, and a card `data-card`. The mouse drags a card
 * anywhere; touch and pen drag it by its handle, so that the board still scrolls.
 */
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type RefObject } from 'react';

export interface Place {
  /** The id of the status. */
  column: string;
  /** Among the cards of the column, without the dragged one. */
  index: number;
}

export interface Dragging {
  key: string;
  over: Place | null;
}

const START_AFTER = 5;
const EDGE = 48;
const SCROLL_STEP = 12;

export function placeAt(board: HTMLElement, key: string, x: number, y: number): Place | null {
  for (const column of board.querySelectorAll<HTMLElement>('[data-column]')) {
    const box = column.getBoundingClientRect();
    if (x < box.left || x > box.right) continue;
    const others = [...column.querySelectorAll<HTMLElement>('[data-card]')].filter(
      (card) => card.dataset.card !== key,
    );
    const index = others.filter((card) => {
      const at = card.getBoundingClientRect();
      return at.top + at.height / 2 < y;
    }).length;
    return { column: column.dataset.column!, index };
  }
  return null;
}

export function useDrag({ board, onStart, onDrop, onEnd }: {
  board: RefObject<HTMLElement | null>;
  onStart: () => void;
  onDrop: (key: string, place: Place) => void;
  onEnd: () => void;
}) {
  const [dragging, setDragging] = useState<Dragging | null>(null);
  const ghost = useRef<HTMLDivElement | null>(null);
  const pointer = useRef({ x: 0, y: 0 });
  const stop = useRef<() => void>(() => {});
  const latest = useRef({ onStart, onDrop, onEnd });
  latest.current = { onStart, onDrop, onEnd };

  useEffect(() => () => stop.current(), []);

  function follow() {
    // Set from code, which the content security policy allows.
    if (ghost.current) ghost.current.style.transform = `translate(${pointer.current.x}px, ${pointer.current.y}px)`;
  }

  function start(event: ReactPointerEvent, key: string) {
    const target = event.target as HTMLElement;
    const onHandle = target.closest('[data-handle]') !== null;
    if (event.button !== 0 || (event.pointerType !== 'mouse' && !onHandle)) return;
    stop.current();
    const id = event.pointerId;
    const from = { x: event.clientX, y: event.clientY };
    let active = false;
    let over: Place | null = null;
    let scrolling: ReturnType<typeof setInterval> | undefined;

    function update() {
      if (!board.current) return;
      over = placeAt(board.current, key, pointer.current.x, pointer.current.y);
      setDragging((old) =>
        old && old.over?.column === over?.column && old.over?.index === over?.index ? old : { key, over },
      );
    }

    function scroll() {
      const area = board.current;
      if (!area) return;
      const box = area.getBoundingClientRect();
      const { x, y } = pointer.current;
      let moved = false;
      if (box.width > 0 && (x > box.right - EDGE || x < box.left + EDGE)) {
        area.scrollLeft += x > box.right - EDGE ? SCROLL_STEP : -SCROLL_STEP;
        moved = true;
      }
      if (y > window.innerHeight - EDGE || y < EDGE) {
        window.scrollBy?.(0, y < EDGE ? -SCROLL_STEP : SCROLL_STEP);
        moved = true;
      }
      if (moved) update();
    }

    function move(event: PointerEvent) {
      if (event.pointerId !== id) return;
      pointer.current = { x: event.clientX, y: event.clientY };
      if (!active) {
        if (Math.hypot(event.clientX - from.x, event.clientY - from.y) < START_AFTER) return;
        active = true;
        latest.current.onStart();
        setDragging({ key, over: null });
        scrolling = setInterval(scroll, 30);
      }
      event.preventDefault();
      follow();
      update();
    }

    function finish(drop: boolean) {
      clearInterval(scrolling);
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', cancel);
      window.removeEventListener('keydown', keydown);
      stop.current = () => {};
      if (!active) return;
      // The click that ends a drag must not open the card.
      const swallow = (click: Event) => {
        click.preventDefault();
        click.stopPropagation();
      };
      window.addEventListener('click', swallow, { capture: true, once: true });
      setTimeout(() => window.removeEventListener('click', swallow, { capture: true }), 0);
      setDragging(null);
      if (drop && over) latest.current.onDrop(key, over);
      latest.current.onEnd();
    }

    function up(event: PointerEvent) {
      if (event.pointerId !== id) return;
      if (active) {
        pointer.current = { x: event.clientX, y: event.clientY };
        update();
      }
      finish(true);
    }
    const cancel = (event: PointerEvent) => event.pointerId === id && finish(false);
    const keydown = (event: KeyboardEvent) => event.key === 'Escape' && finish(false);

    window.addEventListener('pointermove', move, { passive: false });
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', cancel);
    window.addEventListener('keydown', keydown);
    stop.current = () => finish(false);
  }

  return {
    dragging,
    start,
    ghostRef(element: HTMLDivElement | null) {
      ghost.current = element;
      follow();
    },
  };
}
