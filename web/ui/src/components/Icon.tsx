const PATHS = {
  apps: 'M4 4h4v4H4zM12 4h4v4h-4zM4 12h4v4H4zM12 12h4v4h-4z',
  search: 'M9 4a5 5 0 1 1 0 10A5 5 0 0 1 9 4zM13 13l4 4',
  plus: 'M10 4v12M4 10h12',
  bell: 'M5 14V9a5 5 0 0 1 10 0v5l1.5 1h-13zM8.5 17.5h3',
  board: 'M3 4h4v12H3zM8.5 4h4v8h-4zM14 4h3v10h-3z',
  list: 'M7 5h10M7 10h10M7 15h10M3 5h.01M3 10h.01M3 15h.01',
  timeline: 'M3 5h7M7 10h8M5 15h9',
  page: 'M5 3h7l4 4v10H5zM12 3v4h4M8 11h5M8 14h5',
  phone: 'M4 4h3l1.5 4L7 9.5a9 9 0 0 0 4 4l1.5-1.5 4 1.5v3A13 13 0 0 1 4 4z',
  service: 'M10 3l6 3.5v7L10 17l-6-3.5v-7zM4 6.5l6 3.5 6-3.5M10 10v7',
  check: 'M4 10.5l4 4 8-9',
  alert: 'M10 3l8 14H2zM10 8v4M10 14.5v.01',
  clock: 'M10 3a7 7 0 1 1 0 14 7 7 0 0 1 0-14zM10 6v4l3 2',
  sun: 'M10 6.5a3.5 3.5 0 1 1 0 7a3.5 3.5 0 0 1 0-7zM10 2v2M10 16v2M2 10h2M16 10h2M4.3 4.3l1.4 1.4M14.3 14.3l1.4 1.4M4.3 15.7l1.4-1.4M14.3 5.7l1.4-1.4',
  moon: 'M16.5 12.5A7 7 0 0 1 7.5 3.5a7 7 0 1 0 9 9z',
  dot: 'M10 6a4 4 0 1 1 0 8 4 4 0 0 1 0-8z',
  half: 'M10 4a6 6 0 1 1 0 12 6 6 0 0 1 0-12zM10 4v12',
  link: 'M8 12l4-4M7 9l-2 2a3 3 0 0 0 4 4l2-2M13 11l2-2a3 3 0 0 0-4-4L9 7',
  settings: 'M3 6h8M15 6h2M13 4v4M3 14h2M9 14h8M7 12v4',
  chat: 'M3 4h14v9.5H9.5L6 16.5v-3H3z',
  people: 'M8 4a3 3 0 1 1 0 6 3 3 0 0 1 0-6zM3 17a5 5 0 0 1 10 0M14 5.5a2.5 2.5 0 0 1 0 5M15 13a4 4 0 0 1 2.5 4',
  more: 'M3.5 10a1 1 0 1 0 2 0a1 1 0 1 0-2 0M9 10a1 1 0 1 0 2 0a1 1 0 1 0-2 0M14.5 10a1 1 0 1 0 2 0a1 1 0 1 0-2 0',
  menu: 'M3 5h14M3 10h14M3 15h14',
  chevron: 'M6 8l4 4 4-4',
  widen: 'M3 4v12M17 4v12M6 10h8M8.5 7.5L6 10l2.5 2.5M11.5 7.5L14 10l-2.5 2.5',
  narrow: 'M3 4v12M17 4v12M5.5 10H9M11 10h3.5M6.5 7.5L9 10l-2.5 2.5M13.5 7.5L11 10l2.5 2.5',
  close: 'M5 5l10 10M15 5L5 15',
  lock: 'M5 9h10v8H5zM7 9V6.5a3 3 0 0 1 6 0V9',
};

export type IconName = keyof typeof PATHS;

export interface IconProps {
  name: IconName;
  size?: number;
  strokeWidth?: number;
  /** Leave out when the text next to the icon says the same. */
  label?: string;
}

export function Icon({ name, size = 20, strokeWidth = 1.75, label }: IconProps) {
  return (
    <svg
      className="pl-icon"
      width={size}
      height={size}
      viewBox="0 0 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      {...(label ? { role: 'img', 'aria-label': label } : { 'aria-hidden': true })}
    >
      <path d={PATHS[name]} />
    </svg>
  );
}
