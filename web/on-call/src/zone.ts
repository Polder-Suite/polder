/**
 * Dates and times in the time zone of a schedule. A date is `2027-03-28` and a
 * local time is `2027-03-28T09:00`. A day lasts 23 or 25 hours when the clock changes.
 */

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
const formats = new Map<string, Intl.DateTimeFormat>();

/** What the clock in the zone shows, written as if it were UTC. */
function wall(instant: number, timeZone: string): number {
  let format = formats.get(timeZone);
  if (!format) {
    format = new Intl.DateTimeFormat('en-GB', {
      timeZone,
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
      hourCycle: 'h23',
    });
    formats.set(timeZone, format);
  }
  const part = Object.fromEntries(format.formatToParts(instant).map((p) => [p.type, Number(p.value)]));
  return Date.UTC(part.year!, part.month! - 1, part.day!, part.hour!, part.minute!, part.second!);
}

/** Every instant at which the clock shows `local`, the first one first. */
function instants(local: number, timeZone: string): number[] {
  const offsets = [-1.5 * DAY, 0, 1.5 * DAY].map((away) => wall(local + away, timeZone) - (local + away));
  return [...new Set(offsets.map((offset) => local - offset))]
    .filter((instant) => wall(instant, timeZone) === local)
    .sort((a, b) => a - b);
}

export interface Zoned {
  instant: Date;
  /** The clock skips this time, or shows it twice. */
  problem?: 'skipped' | 'twice';
}

/**
 * The instant of a local time, by the same rules as the server: of a time that
 * happens twice the first one counts, and a skipped time becomes the first moment after it.
 */
export function fromLocal(value: string, timeZone: string): Zoned | null {
  const found = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})$/.exec(value);
  if (!found) return null;
  const [year, month, day, hour, minute] = found.slice(1).map(Number) as [number, number, number, number, number];
  const local = Date.UTC(year, month - 1, day, hour, minute);
  if (new Date(local).toISOString().slice(0, 16) !== value) return null;
  for (let skipped = 0; skipped <= 24 * 60; skipped++) {
    const [first, second] = instants(local + skipped * MINUTE, timeZone);
    if (first === undefined) continue;
    const problem = skipped > 0 ? 'skipped' : second !== undefined ? 'twice' : undefined;
    return { instant: new Date(first), problem };
  }
  return null;
}

export function toLocal(instant: string | Date, timeZone: string): string {
  return new Date(wall(new Date(instant).getTime(), timeZone)).toISOString().slice(0, 16);
}

export function addDays(date: string, days: number): string {
  return new Date(Date.parse(`${date}T00:00:00Z`) + days * DAY).toISOString().slice(0, 10);
}

export function mondayOf(date: string): string {
  const weekday = new Date(`${date}T00:00:00Z`).getUTCDay();
  return addDays(date, -((weekday + 6) % 7));
}

export function dayStart(date: string, timeZone: string): Date {
  return fromLocal(`${date}T00:00`, timeZone)!.instant;
}

/** `UTC+2` or `UTC-03:30`, at that moment. */
export function offsetName(instant: string | Date, timeZone: string): string {
  const time = new Date(instant).getTime();
  const minutes = Math.round((wall(time, timeZone) - time) / MINUTE);
  const hours = Math.trunc(Math.abs(minutes) / 60);
  const rest = Math.abs(minutes) % 60;
  return `UTC${minutes < 0 ? '-' : '+'}${hours}${rest ? `:${String(rest).padStart(2, '0')}` : ''}`;
}
