import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { mockApi, TEST_SESSION, WithSession } from '@polder/ui/testing';
import { ALL, list, writes } from '../testing';
import { TeamsPage } from './TeamsPage';

const people = list(
  { id: 'per_1', key: 'noor', name: 'Noor Bakker', email: null },
  { id: 'per_2', key: 'sam', name: 'Sam de Vries', email: null },
);
const orders = { key: 'orders', name: 'Orders', members: ['noor'] };
const show = (permissions = ALL) =>
  render(
    <WithSession session={{ ...TEST_SESSION, permissions }}>
      <TeamsPage />
    </WithSession>,
  );

describe('Teams page', () => {
  it('shows members and a way to the services of a team', async () => {
    mockApi({ 'GET /v1/teams': list(orders), 'GET /v1/people': people });
    show();
    await screen.findByText('Noor Bakker');
    expect(screen.getByRole('link', { name: 'See items of Orders' }).getAttribute('href')).toBe('/items?owner=orders');
  });

  it('sends the whole team, on top of what is saved now', async () => {
    const user = userEvent.setup();
    let teams = [orders];
    const calls = mockApi({
      'GET /v1/teams': () => list(...teams),
      'GET /v1/people': people,
      'PUT /v1/teams/orders': { body: orders },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Edit Orders' }));
    await user.click(screen.getByRole('checkbox', { name: 'Sam de Vries' }));
    // Someone else renamed the team and added a person in the meantime.
    teams = [{ key: 'orders', name: 'Order desk', members: ['noor', 'eva'] }];
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(writes(calls)[0]!.body).toEqual({ name: 'Order desk', members: ['noor', 'eva', 'sam'] });
  });

  it('does not replace a team with the same key, and shows why saving failed', async () => {
    const user = userEvent.setup();
    const calls = mockApi({
      'GET /v1/teams': list(orders),
      'GET /v1/people': people,
      'PUT /v1/teams/new-team': { status: 400, body: { title: 'There is no person x', fix: 'Add them' } },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Add team' }));
    await user.type(screen.getByLabelText('Name'), 'Orders');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('A team already has this key. Choose another one.');
    expect(writes(calls)).toHaveLength(0);

    await user.clear(screen.getByLabelText('Name'));
    await user.type(screen.getByLabelText('Name'), 'New team');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect((await screen.findByRole('alert')).textContent).toContain('There is no person x');
  });

  it('cannot change teams without the permission', async () => {
    mockApi({ 'GET /v1/teams': list(orders), 'GET /v1/people': people });
    show(['teams:read', 'people:read']);
    await screen.findByText('Noor Bakker');
    expect(screen.queryByRole('button')).toBeNull();
  });
});
