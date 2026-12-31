import { render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { PolderApp } from '@polder/ui';
import { mockApi, TEST_SESSION, type Reply } from '@polder/ui/testing';
import { CatalogMenu } from './Menu';
import { nav, routes, settings } from './routes';
import { ALL, list } from './testing';

const FIRST = 'GET /v1/items?limit=200';
const item = (key: string, kind: string) => ({
  key,
  name: key,
  description: null,
  owner: null,
  kind,
  properties: {},
  lifecycle: 'live',
  missing: false,
});

function show(address: string, others: Record<string, Reply>) {
  window.history.replaceState(null, '', address);
  const calls = mockApi({
    'GET /v1/session': { body: { ...TEST_SESSION, permissions: ALL } },
    'GET /v1/teams': list(),
    'GET /v1/items?limit=50': list(item('api', 'service')),
    'GET /v1/items?limit=50&kind=server': list(item('web-1', 'server')),
    ...others,
  });
  render(
    <PolderApp product="catalog" productName="Catalog" nav={nav} menu={CatalogMenu} settings={settings} routes={routes} />,
  );
  return calls;
}
const kinds = async () => within(await screen.findByRole('region', { name: 'Kinds' })).getAllByRole('link');

describe('the menu of Catalog', () => {
  it('counts the kinds that are in use and marks the chosen one', async () => {
    show('/items?kind=server', { [FIRST]: list(item('api', 'service'), item('web-1', 'server'), item('web-2', 'server')) });
    expect((await kinds()).map((link) => link.textContent)).toEqual(['Service1 item', 'Server2 items']);
    expect(screen.getByRole('link', { name: 'Server 2 items' }).getAttribute('aria-current')).toBe('page');
    expect(screen.getByRole('link', { name: 'All items' }).getAttribute('aria-current')).toBeNull();
  });

  it('shows no counts for a catalog too large to count', async () => {
    const none = list();
    const probes = Object.fromEntries(
      ['server', 'cluster', 'database', 'queue', 'storage', 'domain', 'certificate', 'vendor', 'other'].map((kind) => [
        `GET /v1/items?kind=${kind}&limit=1`,
        kind === 'database' ? list(item('db', 'database')) : none,
      ]),
    );
    show('/items', { [FIRST]: { body: { items: [item('api', 'service')], next_cursor: 'api' } }, ...probes });
    expect((await kinds()).map((link) => link.textContent)).toEqual(['Service', 'Database']);
  });

  it('leaves the page working when the kinds cannot load', async () => {
    show('/items', { [FIRST]: { status: 500 } });
    await screen.findByRole('link', { name: 'api' });
    expect(screen.queryByRole('region', { name: 'Kinds' })).toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();
  });
});
