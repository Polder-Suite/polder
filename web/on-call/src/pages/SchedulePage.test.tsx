import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { WithSession, mockApi, choose } from '@polder/ui/testing';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { list, people, readOnly, session } from '../testing';
import { SchedulePage } from './SchedulePage';

const rotation = {
  name: 'Payments',
  time_zone: 'Europe/Amsterdam',
  starts_on: '2027-01-04',
  handoff_time: '09:00:00',
  shift_days: 7,
  people: ['noor', 'eva'],
};
// The week of the change to summer time.
const shifts = '/v1/schedules/payments/shifts?from=2027-03-21T23%3A00%3A00.000Z&until=2027-03-28T22%3A00%3A00.000Z';
const override = {
  person: 'eva',
  from: '2027-03-23T08:00:00Z',
  until: '2027-03-24T08:00:00Z',
  override_id: 'ovr_1',
};
const api = (extra: Parameters<typeof mockApi>[0] = {}) =>
  mockApi({
    'GET /v1/people': people,
    'GET /v1/schedules': list({ id: 'payments', now: { person: 'eva', until: override.until } }),
    'GET /v1/schedules/payments': { body: rotation, headers: { ETag: '"3"' } },
    [`GET ${shifts}`]: list(override),
    ...extra,
  });
const show = (as = session) =>
  render(
    <WithSession session={as}>
      <SchedulePage id="payments" />
    </WithSession>,
  );

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(new Date('2027-03-23T12:00:00Z'));
});

describe('Schedule page', () => {
  it('marks an override with words and removes it after a confirmation', async () => {
    const calls = api({ 'DELETE /v1/schedules/payments/overrides/ovr_1': { status: 204 } });
    show();
    await screen.findByText('Eva Smit, override, now');
    await userEvent.click(screen.getByRole('button', { name: 'Remove override of Eva Smit' }));
    await userEvent.click(screen.getByRole('button', { name: 'Remove override' }));
    await screen.findByText('The override is removed.');
    expect(calls.some((call) => call.method === 'DELETE')).toBe(true);
  });

  it('sends the times of an override as instants, also across the clock change', async () => {
    const user = userEvent.setup();
    const calls = api({ 'POST /v1/schedules/payments/overrides': { status: 201, body: {} } });
    show();
    await user.click(await screen.findByRole('button', { name: 'Add override' }));
    await choose(user, screen.getByLabelText('Person'), 'eva');
    const from = screen.getByLabelText('From (Europe/Amsterdam time)');
    const until = screen.getByLabelText('Until (Europe/Amsterdam time)');
    fireEvent.change(from, { target: { value: '2027-03-28T02:30' } });
    screen.getByText(/The clock skips this time, so it becomes Sun 28 Mar 03:00 \(UTC\+2\)/);
    fireEvent.change(until, { target: { value: '2027-03-27T09:00' } });
    await user.click(screen.getByRole('button', { name: 'Save override' }));
    screen.getByText('Choose a moment after the start.');
    expect(calls.some((call) => call.method === 'POST')).toBe(false);

    fireEvent.change(until, { target: { value: '2027-03-29T09:00' } });
    await user.click(screen.getByRole('button', { name: 'Save override' }));
    await screen.findByText('The override is saved.');
    expect(calls.find((call) => call.method === 'POST')!.body).toEqual({
      person: 'eva',
      from: '2027-03-28T01:00:00.000Z',
      until: '2027-03-29T07:00:00.000Z',
    });
  });

  it('sends If-Match and explains that someone else saved first', async () => {
    const calls = api({
      'PUT /v1/schedules/payments': { status: 412, body: { title: 'This was changed', fix: 'Read it again' } },
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit rotation' }));
    await userEvent.click(screen.getByRole('button', { name: 'Move down Noor Bakker' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save schedule' }));
    await screen.findByText('Someone else changed this schedule.');
    const put = calls.find((call) => call.method === 'PUT')!;
    expect(put.headers['If-Match']).toBe('"3"');
    expect(put.body).toEqual({ ...rotation, people: ['eva', 'noor'] });
    screen.getByRole('button', { name: 'Load their version' });
  });

  it('asks for the next week', async () => {
    const calls = api();
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Next week' }));
    screen.getByRole('heading', { name: 'Mon 29 Mar to Sun 4 Apr' });
    expect(calls.at(-1)!.path).toContain('from=2027-03-28T22%3A00%3A00.000Z');
  });

  it('has no buttons to change anything without the permission', async () => {
    api();
    show(readOnly);
    await screen.findByText('Eva Smit, override, now');
    expect(screen.queryByRole('button', { name: /Add override|Edit rotation|Remove override/ })).toBeNull();
  });
});
