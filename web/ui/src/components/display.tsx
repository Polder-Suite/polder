import { useId, useRef, type KeyboardEvent, type ReactNode } from 'react';
import { Icon, type IconName } from './Icon';

export type Tone = 'neutral' | 'progress' | 'success' | 'warning' | 'danger';

const TONE_ICONS: Record<Tone, IconName> = {
  neutral: 'dot',
  progress: 'half',
  success: 'check',
  warning: 'clock',
  danger: 'alert',
};

export function StatusTag({ tone = 'neutral', children }: { tone?: Tone; children: ReactNode }) {
  return (
    <span className={`pl-tag pl-tag--${tone}`}>
      <Icon name={TONE_ICONS[tone]} size={14} strokeWidth={2.5} />
      {children}
    </span>
  );
}

export interface AvatarProps {
  name: string;
  /** A thing is a service or team. An organisation of one word shows two of its letters. */
  kind?: 'person' | 'thing' | 'organisation';
  size?: 24 | 28 | 32 | 36 | 56 | 64;
  /** Set when the name is written next to it, so that it is not read twice. */
  decorative?: boolean;
}

export function Avatar({ name, kind = 'person', size = 28, decorative }: AvatarProps) {
  const words = name.split(/[\s-]+/).filter(Boolean);
  const letters =
    kind === 'organisation' && words.length === 1
      ? Array.from(words[0]!).slice(0, 2)
      : words.slice(0, 2).map((word) => Array.from(word)[0]);
  const initials = letters.join('').toUpperCase();
  return (
    <span
      className={`pl-avatar pl-avatar--${size}${kind === 'person' ? '' : ' pl-avatar--thing'}`}
      title={name}
      {...(decorative ? { 'aria-hidden': true } : { role: 'img', 'aria-label': name })}
    >
      {initials}
    </span>
  );
}

export interface TabsProps {
  label: string;
  items: string[];
  value: string;
  onChange: (item: string) => void;
  /** The content of the selected tab. */
  children: ReactNode;
}

export function Tabs({ label, items, value, onChange, children }: TabsProps) {
  const id = useId();
  const list = useRef<HTMLDivElement>(null);

  function onKeyDown(event: KeyboardEvent, index: number) {
    const step = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0;
    if (!step) return;
    event.preventDefault();
    const next = (index + step + items.length) % items.length;
    onChange(items[next]!);
    (list.current?.children[next] as HTMLElement | undefined)?.focus();
  }

  return (
    <div className="pl-stack">
      <div className="pl-tabs" role="tablist" aria-label={label} ref={list}>
        {items.map((item, index) => (
          <button
            key={item}
            type="button"
            role="tab"
            id={`${id}-${index}`}
            aria-selected={item === value}
            aria-controls={`${id}-panel`}
            tabIndex={item === value ? 0 : -1}
            onClick={() => onChange(item)}
            onKeyDown={(event) => onKeyDown(event, index)}
          >
            {item}
          </button>
        ))}
      </div>
      <div role="tabpanel" id={`${id}-panel`} aria-labelledby={`${id}-${items.indexOf(value)}`}>
        {children}
      </div>
    </div>
  );
}

export interface BannerProps {
  tone?: Exclude<Tone, 'neutral'>;
  title?: string;
  action?: ReactNode;
  children?: ReactNode;
}

export function Banner({ tone = 'progress', title, action, children }: BannerProps) {
  return (
    <div className={`pl-banner pl-banner--${tone}`} role={tone === 'danger' ? 'alert' : 'status'}>
      <Icon name={TONE_ICONS[tone]} />
      <div>
        {title && <strong>{title} </strong>}
        {children}
      </div>
      {action}
    </div>
  );
}
