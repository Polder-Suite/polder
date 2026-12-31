import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { WithSession, mockApi, choose } from '@polder/ui/testing';
import { describe, expect, it } from 'vitest';
import { list, people, readOnly, session } from '../testing';
import { SchedulesPage } from './SchedulesPage';

const payments = {
  id: 'payments',
  name: 'Payments',
  time_zone: 'Europe/Amsterdam',
  shift_days: 7,
  people: ['noor'],
  now: { person: 'noor', until: null },
};
const show = (as = session) =>
  render(
    <WithSession session={as}>
      <SchedulesPage />
    </WithSession>,
  );

describe('Schedules page', () => {
  it('shows who is on call and does not replace a schedule with the same key', async () => {
    const user = userEvent.setup();
    const calls = mockApi({ 'GET /v1/people': people, 'GET /v1/schedules': list(payments) });
    show();
    await screen.findByText('Noor Bakker is on call');
    await user.click(screen.getByRole('button', { name: 'New schedule' }));
    await user.type(screen.getByLabelText('Name'), 'Payments');
    screen.getByText('A schedule already has this key. Choose another one.');
    await choose(user, screen.getByLabelText('Add a person'), 'eva');
    await user.click(screen.getByRole('button', { name: 'Save schedule' }));
    expect(calls.some((call) => call.method === 'PUT')).toBe(false);
  });

  it('cannot create without the permission', async () => {
    mockApi({ 'GET /v1/people': people, 'GET /v1/schedules': list() });
    window.history.replaceState(null, '', '/schedules?new');
    show(readOnly);
    await screen.findByRole('heading', { name: 'There are no schedules yet' });
    expect(screen.queryByRole('button')).toBeNull();
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});
