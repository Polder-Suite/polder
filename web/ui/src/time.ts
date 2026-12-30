/** Times in the viewer's own time zone, unless `timeZone` says otherwise. */

export interface TimeOptions {
  timeZone?: string;
  /** What counts as today. */
  now?: Date;
}

type Moment = string | Date;

function parts(value: Moment, timeZone: string | undefined) {
  const format = new Intl.DateTimeFormat('en-GB', {
    timeZone,
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    weekday: 'short',
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  });
  const found = Object.fromEntries(format.formatToParts(new Date(value)).map((part) => [part.type, part.value]));
  return found as Record<'year' | 'month' | 'day' | 'weekday' | 'hour' | 'minute', string>;
}

/** `14:02` */
export function formatTime(value: Moment, options: TimeOptions = {}): string {
  const { hour, minute } = parts(value, options.timeZone);
  return `${hour}:${minute}`;
}

/** `Mon 28`, for the columns of a schedule. */
export function formatDay(value: Moment, options: TimeOptions = {}): string {
  const { weekday, day } = parts(value, options.timeZone);
  return `${weekday} ${day}`;
}

/** `Fri 8 Jan`, with the year when it is not this year. */
export function formatDate(value: Moment, options: TimeOptions = {}): string {
  const date = parts(value, options.timeZone);
  const thisYear = parts(options.now ?? new Date(), options.timeZone).year;
  const year = date.year === thisYear ? '' : ` ${date.year}`;
  return `${date.weekday} ${date.day} ${date.month}${year}`;
}

/** `Today 14:36`, `Yesterday 11:20`, `Tomorrow 09:00` or `Fri 8 Jan 09:00`. */
export function formatDateTime(value: Moment, options: TimeOptions = {}): string {
  const now = options.now ?? new Date();
  const sameDay = (other: Date) => {
    const a = parts(value, options.timeZone);
    const b = parts(other, options.timeZone);
    return a.year === b.year && a.month === b.month && a.day === b.day;
  };
  // Noon today, so that a day of 23 or 25 hours cannot skip a date.
  const { hour, minute } = parts(now, options.timeZone);
  const noon = now.getTime() + ((12 - Number(hour)) * 60 - Number(minute)) * 60_000;
  const around: [number, string][] = [
    [0, 'Today'],
    [-1, 'Yesterday'],
    [1, 'Tomorrow'],
  ];
  const near = around.find(([days]) => sameDay(new Date(noon + days * 86_400_000)));
  return `${near ? near[1] : formatDate(value, { ...options, now })} ${formatTime(value, options)}`;
}

/** `4 minutes ago`, `in 2 days` or `now`. */
export function formatRelative(value: Moment, options: TimeOptions = {}): string {
  const seconds = (new Date(value).getTime() - (options.now ?? new Date()).getTime()) / 1000;
  const format = new Intl.RelativeTimeFormat('en-GB', { numeric: 'auto' });
  if (Math.abs(seconds) < 60) return 'now';
  if (Math.abs(seconds) < 3600) return format.format(Math.trunc(seconds / 60), 'minute');
  if (Math.abs(seconds) < 86_400) return format.format(Math.trunc(seconds / 3600), 'hour');
  return format.format(Math.trunc(seconds / 86_400), 'day');
}

/** Such as `Europe/Amsterdam`. */
export function viewerTimeZone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone;
}
