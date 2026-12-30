/** A week of a schedule, in the days of its time zone. */
import type { Shift } from '@polder/ui';
import type { Planned } from './model';
import { addDays, dayStart } from './zone';

export interface Week {
  dates: string[];
  /** The start of every day, and the end of the last one. */
  bounds: Date[];
}

export function weekFrom(monday: string, timeZone: string): Week {
  const dates = Array.from({ length: 7 }, (_, day) => addDays(monday, day));
  const bounds = [...dates, addDays(monday, 7)].map((date) => dayStart(date, timeZone));
  return { dates, bounds };
}

/** How many days into the week a moment is. Every day is one wide, whatever its length. */
function position(moment: number, bounds: Date[]): number {
  for (let day = 0; day < bounds.length - 1; day++) {
    const start = bounds[day]!.getTime();
    const end = bounds[day + 1]!.getTime();
    if (moment < end) return day + Math.max(0, moment - start) / (end - start);
  }
  return bounds.length - 1;
}

/** The bar of the week: the planned shifts with the times without anyone between them. */
export function weekShifts(
  planned: Planned[],
  { bounds }: Week,
  look: (shift: Planned) => Omit<Shift, 'days'>,
): Shift[] {
  const shifts: Shift[] = [];
  let reached = 0;
  for (const shift of planned) {
    const from = position(Date.parse(shift.from), bounds);
    const until = position(Date.parse(shift.until), bounds);
    if (from - reached > 1e-9) shifts.push({ person: null, days: from - reached });
    shifts.push({ ...look(shift), days: until - from });
    reached = until;
  }
  if (bounds.length - 1 - reached > 1e-9) shifts.push({ person: null, days: bounds.length - 1 - reached });
  return shifts;
}
