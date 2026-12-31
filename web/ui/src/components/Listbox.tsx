import { Fragment, useLayoutEffect, useRef, type RefObject } from 'react';
import { Icon } from './Icon';

export interface Option {
  value: string;
  label: string;
  disabled?: boolean;
  /** Options next to each other with the same group get its name above them. */
  group?: string;
}

export interface ListboxProps {
  id: string;
  label: string;
  open: boolean;
  /** The field that the list belongs to. */
  anchor: RefObject<HTMLElement | null>;
  options: Option[];
  /** The option that the keyboard is on, or -1. */
  active: number;
  /** The option with the tick, or -1. */
  chosen: number;
  /** What `aria-selected` marks: the chosen option, or the one the keyboard is on. */
  selected: 'chosen' | 'active';
  onPick: (index: number) => void;
  onClose: () => void;
}

export const optionId = (list: string, index: number) => `${list}-${index}`;

const GAP = 4;
const EDGE = 8;
const TALLEST = 320;
/** With this much room below, the list stays below and scrolls. */
const ENOUGH = 180;

/**
 * The opened list of a drop-down. It is in the top layer, so a dialog does not cut it off. Around it
 * is a see-through screen, so that a tap next to the list closes it and presses nothing else.
 */
export function Listbox(props: ListboxProps) {
  const { id, label, open, anchor, options, active, chosen, selected, onPick, onClose } = props;
  const layer = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLUListElement>(null);

  useLayoutEffect(() => {
    if (!open) return;
    const screen = layer.current!;
    screen.showPopover?.();
    const view = window.visualViewport;
    function place() {
      const panel = list.current!;
      const field = anchor.current!.getBoundingClientRect();
      const top = view?.offsetTop ?? 0;
      const bottom = top + (view?.height ?? window.innerHeight);
      const width = document.documentElement.clientWidth || window.innerWidth;
      panel.style.minWidth = `${Math.min(field.width, width - 2 * EDGE)}px`;
      panel.style.maxWidth = `${width - 2 * EDGE}px`;
      const wanted = Math.min(panel.scrollHeight + 2, TALLEST);
      const below = bottom - field.bottom - GAP - EDGE;
      const above = field.top - top - GAP - EDGE;
      const up = below < Math.min(wanted, ENOUGH) && above > below;
      const height = Math.max(0, Math.min(wanted, up ? above : below));
      panel.style.maxHeight = `${height}px`;
      panel.style.top = `${up ? field.top - GAP - height : field.bottom + GAP}px`;
      panel.style.left = `${Math.max(EDGE, Math.min(field.left, width - EDGE - panel.offsetWidth))}px`;
    }
    // A turned phone can leave the field off the screen.
    function resize() {
      anchor.current!.scrollIntoView?.({ block: 'nearest' });
      place();
    }
    place();
    const events: [EventTarget | null, string][] = [
      [window, 'scroll'],
      [view, 'resize'],
      [view, 'scroll'],
    ];
    window.addEventListener('resize', resize);
    events.forEach(([target, name]) => target?.addEventListener(name, place, true));
    return () => {
      window.removeEventListener('resize', resize);
      events.forEach(([target, name]) => target?.removeEventListener(name, place, true));
      if (screen.isConnected && screen.matches('[popover]')) screen.hidePopover?.();
    };
  }, [open, anchor, options.length]);

  // Shows the option the keyboard is on, and the chosen one when the list opens.
  const show = active >= 0 ? active : chosen;
  useLayoutEffect(() => {
    const panel = list.current;
    const option = open && show >= 0 ? document.getElementById(optionId(id, show)) : null;
    if (!panel || !option) return;
    const end = option.offsetTop + option.offsetHeight;
    if (option.offsetTop < panel.scrollTop) panel.scrollTop = option.offsetTop;
    else if (end > panel.scrollTop + panel.clientHeight) panel.scrollTop = end - panel.clientHeight;
  }, [open, id, show]);

  const groups: { name?: string; from: number; options: Option[] }[] = [];
  options.forEach((option, index) => {
    const last = groups[groups.length - 1];
    if (last && last.name === option.group) last.options.push(option);
    else groups.push({ name: option.group, from: index, options: [option] });
  });

  const item = (option: Option, index: number) => (
    <li
      key={index}
      id={optionId(id, index)}
      role="option"
      data-value={option.value}
      className={index === active ? 'pl-option pl-option--active' : 'pl-option'}
      aria-selected={index === (selected === 'chosen' ? chosen : active)}
      aria-disabled={option.disabled || undefined}
      onClick={() => !option.disabled && onPick(index)}
    >
      <span>{option.label}</span>
      {index === chosen && <Icon name="check" size={16} />}
    </li>
  );

  return (
    <div
      ref={layer}
      popover="manual"
      className="pl-layer"
      hidden={!open}
      // Keeps the focus in the field.
      onMouseDown={(event) => event.preventDefault()}
      onClick={(event) => {
        event.preventDefault();
        event.stopPropagation();
        if (!list.current!.contains(event.target as Node)) onClose();
      }}
    >
      <ul ref={list} id={id} role="listbox" aria-label={label} className="pl-listbox">
        {open &&
          groups.map((group) => (
            <Fragment key={group.from}>
              {group.name === undefined ? (
                group.options.map((option, index) => item(option, group.from + index))
              ) : (
                <li role="presentation">
                  <ul role="group" aria-label={group.name}>
                    <li role="presentation" aria-hidden="true" className="pl-listbox__group">
                      {group.name}
                    </li>
                    {group.options.map((option, index) => item(option, group.from + index))}
                  </ul>
                </li>
              )}
            </Fragment>
          ))}
      </ul>
    </div>
  );
}
