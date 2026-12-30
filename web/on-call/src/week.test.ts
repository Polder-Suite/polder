import { describe, expect, it } from 'vitest';
import { weekFrom, weekShifts } from './week';

describe('a week of a schedule', () => {
  it('starts and ends at midnight in the schedule, also when the clock changes', () => {
    const week = weekFrom('2027-03-22', 'Europe/Amsterdam');
    expect(week.bounds[0]!.toISOString()).toBe('2027-03-21T23:00:00.000Z');
    expect(week.bounds[7]!.toISOString()).toBe('2027-03-28T22:00:00.000Z');
    expect(week.dates.at(-1)).toBe('2027-03-28');
  });

  it('gives every day the same width and shows time without anyone', () => {
    const week = weekFrom('2027-03-22', 'Europe/Amsterdam');
    // Sunday has 23 hours, so 10:30 UTC is halfway.
    const planned = [
      { person: 'noor', from: '2027-03-28T10:30:00Z', until: '2027-03-28T22:00:00Z', override_id: null },
    ];
    const shifts = weekShifts(planned, week, (shift) => ({ person: shift.person }));
    expect(shifts).toEqual([
      { person: null, days: 6.5 },
      { person: 'noor', days: 0.5 },
    ]);
  });
});
