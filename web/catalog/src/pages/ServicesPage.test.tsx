import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { mockApi, TEST_SESSION, WithSession, choose } from '@polder/ui/testing';
import { ALL, list, writes } from '../testing';
import { ServicesPage } from './ServicesPage';

const service = (key: string, more: object = {}) => ({
  key,
  name: key,
  description: null,
  owner: null,
  missing: false,
  ...more,
});
const teams = list({ key: 'orders', name: 'Orders', members: [] });
const show = (permissions = ALL) =>
  render(
    <WithSession session={{ ...TEST_SESSION, permissions }}>
      <ServicesPage />
    </WithSession>,
  );

describe('Services page', () => {
  it('lists services with owner and missing mark, and loads more', async () => {
    const user = userEvent.setup();
    mockApi({
      'GET /v1/teams': teams,
      'GET /v1/services?limit=50': {
        body: { items: [service('checkout', { owner: 'orders', missing: true })], next_cursor: 'checkout' },
      },
      'GET /v1/services?limit=50&cursor=checkout': list(service('search')),
    });
    show();
    await screen.findByRole('link', { name: 'checkout' });
    screen.getByText('Missing');
    await screen.findAllByText('Orders');
    await user.click(screen.getByRole('button', { name: 'Load more' }));
    await screen.findByRole('link', { name: 'search' });
    screen.getByRole('link', { name: 'checkout' });
    expect(screen.queryByRole('button', { name: 'Load more' })).toBeNull();
  });

  it('keeps the search and the owner in the address', async () => {
    const user = userEvent.setup();
    window.history.replaceState(null, '', '/?owner=orders');
    const calls = mockApi({
      'GET /v1/teams': teams,
      'GET /v1/services?limit=50&owner=orders': list(service('checkout')),
      'GET /v1/services?limit=50&q=pay&owner=orders': list(),
    });
    show();
    await screen.findByRole('link', { name: 'checkout' });
    await user.type(screen.getByLabelText('Search'), 'pay');
    await screen.findByRole('heading', { name: 'No services match' });
    expect(window.location.search).toBe('?owner=orders&q=pay');
    // Debounced: not one call for every letter.
    expect(calls.filter((call) => call.path.includes('q=p'))).toHaveLength(1);
    await user.click(screen.getByRole('button', { name: 'Clear the filters' }));
    await waitFor(() => expect(screen.getByLabelText<HTMLInputElement>('Search').value).toBe(''));
  });

  it('shows first steps when the catalog is empty', async () => {
    mockApi({ 'GET /v1/teams': list(), 'GET /v1/services?limit=50': list() });
    show();
    await screen.findByRole('heading', { name: 'Your catalog is empty' });
    expect(screen.getByLabelText('Example of a sync').textContent).toContain('/v1/sources/aws/services');
    screen.getByRole('link', { name: 'Go to teams' });
  });

  it('adds a service, but does not overwrite one with the same key', async () => {
    const user = userEvent.setup();
    const calls = mockApi({
      'GET /v1/teams': teams,
      'GET /v1/services?limit=50': list(service('search')),
      'GET /v1/services/search': { body: service('search') },
      'PUT /v1/services/web-shop': { body: service('web-shop') },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Add service' }));
    await user.type(screen.getByLabelText('Name'), 'Search');
    await user.click(screen.getAllByRole('button', { name: 'Add service' }).at(-1)!);
    await screen.findByText('A service already has this key. Choose another one.');
    expect(writes(calls)).toHaveLength(0);

    await user.clear(screen.getByLabelText('Name'));
    await user.type(screen.getByLabelText('Name'), 'Web shop');
    await choose(user, screen.getAllByLabelText('Owner team').at(-1)!, 'orders');
    await user.click(screen.getAllByRole('button', { name: 'Add service' }).at(-1)!);
    await waitFor(() => expect(window.location.pathname).toBe('/services/web-shop'));
    expect(writes(calls)[0]!.body).toEqual({ name: 'Web shop', owner: 'orders' });
  });

  it('shows the error when the list cannot be loaded', async () => {
    mockApi({ 'GET /v1/services?limit=50': { status: 403, body: { title: 'No permission', fix: 'Ask' } } });
    show(['services:read']);
    expect((await screen.findByRole('alert')).textContent).toContain('No permission');
  });

  it('cannot add a service without the permission', async () => {
    mockApi({ 'GET /v1/teams': teams, 'GET /v1/services?limit=50': list() });
    show(['services:read', 'teams:read']);
    await screen.findByRole('heading', { name: 'Your catalog is empty' });
    expect(screen.queryByRole('button', { name: 'Add service' })).toBeNull();
    expect(screen.queryByRole('link', { name: 'Go to teams' })).toBeNull();
  });
});
