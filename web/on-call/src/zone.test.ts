import { describe, expect, it } from 'vitest';
import { addDays, dayStart, fromLocal, mondayOf, offsetName, toLocal } from './zone';

const amsterdam = 'Europe/Amsterdam';
const iso = (value: string, zone = amsterdam) => fromLocal(value, zone)!.instant.toISOString();
const hours = (date: string, zone = amsterdam) =>
  (dayStart(addDays(date, 1), zone).getTime() - dayStart(date, zone).getTime()) / 3_600_000;

describe('times in the time zone of a schedule', () => {
  it('uses the offset of that day', () => {
    expect(iso('2027-03-27T09:00')).toBe('2027-03-27T08:00:00.000Z');
    expect(iso('2027-03-28T09:00')).toBe('2027-03-28T07:00:00.000Z');
    expect(iso('2027-11-01T09:00')).toBe('2027-11-01T08:00:00.000Z');
  });

  it('moves a skipped time to the first moment after it', () => {
    expect(fromLocal('2027-03-28T02:30', amsterdam)!.problem).toBe('skipped');
    expect(iso('2027-03-28T02:30')).toBe('2027-03-28T01:00:00.000Z');
    expect(iso('2027-03-14T02:30', 'America/New_York')).toBe('2027-03-14T07:00:00.000Z');
  });

  it('takes the first of a time that happens twice', () => {
    expect(fromLocal('2027-10-31T02:30', amsterdam)!.problem).toBe('twice');
    expect(iso('2027-10-31T02:30')).toBe('2027-10-31T00:30:00.000Z');
    expect(iso('2027-11-07T01:30', 'America/New_York')).toBe('2027-11-07T05:30:00.000Z');
  });

  it('knows days of 23 and 25 hours', () => {
    expect(hours('2027-03-28')).toBe(23);
    expect(hours('2027-10-31')).toBe(25);
    expect(hours('2027-10-30')).toBe(24);
  });

  it('writes local times and offsets', () => {
    expect(toLocal('2027-10-31T01:30:00Z', amsterdam)).toBe('2027-10-31T02:30');
    expect(offsetName('2027-01-01T00:00:00Z', amsterdam)).toBe('UTC+1');
    expect(offsetName('2027-01-01T00:00:00Z', 'America/St_Johns')).toBe('UTC-3:30');
    expect(mondayOf('2027-01-03')).toBe('2026-12-28');
    expect(mondayOf('2027-01-04')).toBe('2027-01-04');
  });

  it('refuses what is not a date and time', () => {
    expect(fromLocal('', amsterdam)).toBeNull();
    expect(fromLocal('2027-02-31T09:00', amsterdam)).toBeNull();
  });
});
