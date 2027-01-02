import { render, screen, within } from '@testing-library/react';
import { mockApi, TEST_SESSION, WithSession } from '@polder/ui/testing';
import { describe, expect, it } from 'vitest';
import { LimitsPage } from './pages/LimitsPage';

const list = (...items: unknown[]) => ({ body: { items, next_cursor: null } });
const show = (permissions = ['accounts:write']) =>
  render(
    <WithSession session={{ ...TEST_SESSION, permissions }}>
      <LimitsPage />
    </WithSession>,
  );
const at = (path: string) => `${window.location.origin}${path}`;
const PRODUCTS = list(
  { id: 'work', name: 'Polder Work', address: at('/work') },
  { id: 'docs', name: 'Polder Docs', address: at('/docs') },
  { id: 'catalog', name: 'Polder Catalog', address: 'https://catalog.example' },
);

describe('Limits in Hub', () => {
  it('shows what every product says, and where you must sign in first', async () => {
    mockApi({
      'GET /v1/limits': list({ resource: 'workspaces', what: 'workspaces', most: 20, used: 20 }),
      'GET /v1/products': PRODUCTS,
      'GET /work/v1/limits': list(
        { resource: 'items', what: 'items', most: 20000, used: 17000 },
        { resource: 'comments', what: 'comments on one item', most: 500, used: null },
      ),
      'GET /docs/v1/limits': { status: 401, body: { code: 'unauthorized', title: 'No', fix: 'Sign in' } },
    });
    show();
    const row = async (product: string, name: RegExp) =>
      within(await screen.findByRole('region', { name: product })).getByRole('row', { name });
    within(await row('Polder Hub', /20 workspaces/)).getByText('Full');
    within(await row('Polder Work', /20,000 items/)).getByText('Almost full');
    within(await row('Polder Work', /500 comments on one item/)).getByText('Counted for each');
    screen.getByRole('link', { name: 'Open Polder Docs' });
    expect(screen.getByRole('link', { name: 'Open Polder Catalog' }).getAttribute('href')).toBe(
      'https://catalog.example/#sign-in',
    );
  });

  it('says so when there are none', async () => {
    mockApi({ 'GET /v1/limits': list(), 'GET /v1/products': PRODUCTS });
    show();
    await screen.findByRole('heading', { name: 'No limits' });
  });

  it('asks nothing for someone who is not an admin', () => {
    const calls = mockApi({});
    show(['people:read']);
    screen.getByRole('heading', { name: 'Only for admins' });
    expect(calls).toHaveLength(0);
  });
});
