import { describe, expect, it } from 'vitest';
import { formatDate, formatDateTime, formatDay, formatRelative, formatTime } from './time';

const timeZone = 'Europe/Amsterdam';
const now = new Date('2026-12-30T12:00:00Z');

describe('time', () => {
  it('shows the time in the given zone', () => {
    expect(formatTime('2026-12-30T13:02:00Z', { timeZone })).toBe('14:02');
    expect(formatTime('2026-06-30T13:02:00Z', { timeZone })).toBe('15:02');
    expect(formatTime('2026-12-30T23:00:00Z', { timeZone })).toBe('00:00');
    expect(formatDay('2026-12-28T12:00:00Z', { timeZone })).toBe('Mon 28');
  });

  it('names the days around today, as that zone sees them', () => {
    const at = (value: string) => formatDateTime(value, { timeZone, now });
    expect(at('2026-12-30T13:36:00Z')).toBe('Today 14:36');
    expect(at('2026-12-29T23:30:00Z')).toBe('Today 00:30');
    expect(at('2026-12-29T10:20:00Z')).toBe('Yesterday 11:20');
    expect(at('2026-12-31T08:00:00Z')).toBe('Tomorrow 09:00');
    expect(at('2027-01-08T08:00:00Z')).toBe('Fri 8 Jan 2027 09:00');
    expect(formatDate('2026-12-25T08:00:00Z', { timeZone, now })).toBe('Fri 25 Dec');
  });

  it('keeps yesterday right across a clock change', () => {
    const night = new Date('2026-03-29T22:30:00Z'); // 00:30 on 30 March, after a day of 23 hours
    expect(formatDateTime('2026-03-29T10:00:00Z', { timeZone, now: night })).toBe('Yesterday 12:00');
  });

  it('says how long ago', () => {
    expect(formatRelative('2026-12-30T11:59:40Z', { now })).toBe('now');
    expect(formatRelative('2026-12-30T11:56:00Z', { now })).toBe('4 minutes ago');
    expect(formatRelative('2027-01-01T12:00:00Z', { now })).toBe('in 2 days');
  });
});
