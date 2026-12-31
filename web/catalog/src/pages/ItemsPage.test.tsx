import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { mockApi, TEST_SESSION, WithSession, choose } from '@polder/ui/testing';
import { ALL, list, writes } from '../testing';
import { ItemsPage } from './ItemsPage';

const item = (key: string, more: object = {}) => ({
  key,
  name: key,
  description: null,
  owner: null,
  kind: 'service',
  properties: {},
  lifecycle: 'live',
  missing: false,
  ...more,
});
const teams = list({ key: 'orders', name: 'Orders', members: [] });
const show = (permissions = ALL) =>
  render(
    <WithSession session={{ ...TEST_SESSION, permissions }}>
      <ItemsPage />
    </WithSession>,
  );

describe('Items page', () => {
  it('lists items with kind, owner, lifecycle and missing mark, and loads more', async () => {
    const user = userEvent.setup();
    mockApi({
      'GET /v1/teams': teams,
      'GET /v1/items?limit=50': {
        body: {
          items: [item('db', { kind: 'database', owner: 'orders', missing: true, lifecycle: 'planned' })],
          next_cursor: 'db',
        },
      },
      'GET /v1/items?limit=50&cursor=db': list(item('search')),
    });
    show();
    const link = await screen.findByRole('link', { name: 'db' });
    expect(link.getAttribute('href')).toBe('/items/db');
    const row = within(link.closest('li')!);
    row.getByText('Database');
    row.getByText('Planned');
    row.getByText('Missing');
    await screen.findAllByText('Orders');
    await user.click(screen.getByRole('button', { name: 'Load more' }));
    await screen.findByRole('link', { name: 'search' });
    screen.getByRole('link', { name: 'db' });
    expect(screen.queryByRole('button', { name: 'Load more' })).toBeNull();
  });

  it('keeps the search and the filters in the address', async () => {
    const user = userEvent.setup();
    window.history.replaceState(null, '', '/items?kind=server');
    const calls = mockApi({
      'GET /v1/teams': teams,
      'GET /v1/items?limit=50&kind=server': list(item('box', { kind: 'server' })),
      'GET /v1/items?limit=50&kind=server&owner=orders': list(item('box', { kind: 'server' })),
      'GET /v1/items?limit=50&kind=server&owner=orders&lifecycle=retired': list(item('old', { kind: 'server' })),
      'GET /v1/items?limit=50&q=pay&kind=server&owner=orders&lifecycle=retired': list(),
    });
    show();
    await screen.findByRole('link', { name: 'box' });
    await choose(user, screen.getByLabelText('Owner team'), 'orders');
    await choose(user, screen.getByLabelText('Lifecycle'), 'retired');
    await screen.findByRole('link', { name: 'old' });
    await user.type(screen.getByLabelText('Search'), 'pay');
    await screen.findByRole('heading', { name: 'No items match' });
    expect(window.location.search).toBe('?kind=server&owner=orders&lifecycle=retired&q=pay');
    // Debounced: not one call for every letter.
    expect(calls.filter((call) => call.path.includes('q=p'))).toHaveLength(1);
    await user.click(screen.getByRole('button', { name: 'Clear the filters' }));
    await waitFor(() => expect(screen.getByLabelText<HTMLInputElement>('Search').value).toBe(''));
    expect(window.location.pathname).toBe('/items');
  });

  it('shows first steps when the catalog is empty', async () => {
    mockApi({ 'GET /v1/teams': list(), 'GET /v1/items?limit=50': list() });
    show();
    await screen.findByRole('heading', { name: 'Your catalog is empty' });
    expect(screen.getByLabelText('Example of a sync').textContent).toContain('/v1/sources/aws/items');
    screen.getByRole('link', { name: 'Go to teams' });
  });

  it('adds an item with its kind and properties, but not under a key that exists', async () => {
    const user = userEvent.setup();
    const calls = mockApi({
      'GET /v1/teams': teams,
      'GET /v1/items?limit=50': list(item('search')),
      'GET /v1/items/search': { body: item('search') },
      'PUT /v1/items/main-db': { body: item('main-db') },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Add item' }));
    const dialog = within(screen.getByRole('dialog'));
    const submit = () => user.click(dialog.getByRole('button', { name: 'Add item' }));
    await user.type(dialog.getByLabelText('Name'), 'Search');
    await submit();
    await screen.findByText('An item already has this key. Choose another one.');
    expect(writes(calls)).toHaveLength(0);

    await user.clear(dialog.getByLabelText('Name'));
    await user.type(dialog.getByLabelText('Name'), 'Main db');
    await choose(user, dialog.getByLabelText('Kind'), 'database');
    await choose(user, dialog.getByLabelText('Owner team'), 'orders');
    await user.click(dialog.getByRole('button', { name: 'Add property' }));
    await user.type(dialog.getByLabelText('Property name'), 'environment');
    await user.type(dialog.getByLabelText('Value'), 'production');
    await submit();
    await waitFor(() => expect(window.location.pathname).toBe('/items/main-db'));
    expect(writes(calls)[0]!.body).toEqual({
      name: 'Main db',
      owner: 'orders',
      kind: 'database',
      lifecycle: 'live',
      properties: { environment: 'production' },
    });
  });

  it('shows the error when the list cannot be loaded', async () => {
    mockApi({ 'GET /v1/items?limit=50': { status: 403, body: { title: 'No permission', fix: 'Ask' } } });
    show(['services:read']);
    expect((await screen.findByRole('alert')).textContent).toContain('No permission');
  });

  it('cannot add an item without the permission', async () => {
    mockApi({ 'GET /v1/teams': teams, 'GET /v1/items?limit=50': list() });
    show(['services:read', 'teams:read']);
    await screen.findByRole('heading', { name: 'Your catalog is empty' });
    expect(screen.queryByRole('button', { name: 'Add item' })).toBeNull();
    expect(screen.queryByRole('link', { name: 'Go to teams' })).toBeNull();
  });
});
