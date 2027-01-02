import { render, screen } from '@testing-library/react';
import { mockApi, TEST_SESSION, WithWorkspaces } from '@polder/ui/testing';
import type { ReactNode } from 'react';
import { describe, expect, it } from 'vitest';
import { ItemPage } from './pages/ItemPage';
import { ItemsPage } from './pages/ItemsPage';
import { ALL, list } from './testing';

const READ_ONLY = /You can read this, but not change it. An admin of/;
const GENERAL = { key: 'general', name: 'General', archived: false, private: false, can_change: false };
const web = {
  key: 'web',
  name: 'web',
  description: null,
  owner: null,
  kind: 'service',
  workspace: 'general',
  properties: {},
  lifecycle: 'live',
  missing: false,
  set_by_hand: { name: null, description: null, owner: null, kind: null, properties: {}, lifecycle: 'live' },
  sources: [],
  relations: [],
  incoming: [],
};

function show(page: ReactNode) {
  mockApi({
    'GET /v1/workspaces': list(GENERAL),
    'GET /v1/teams': list(),
    'GET /v1/people': list(),
    'GET /v1/items?limit=50': list(web),
    'GET /v1/items?limit=200': list(web),
    'GET /v1/items/web': { body: web, headers: { ETag: '"1"' } },
    'GET /v1/items/web/impact?direction=up&depth=20': list(),
    'GET /v1/items/web/impact?direction=down&depth=20': list(),
    'GET /v1/changes?service=web&limit=5': list(),
  });
  render(<WithWorkspaces session={{ ...TEST_SESSION, permissions: ALL }}>{page}</WithWorkspaces>);
}
const CHANGES = /Actions for|New|Make|Save|Edit|Add|Remove|Retire|Delete/;

describe('Catalog for someone who can only read', () => {
  it('lists items without a way to make one', async () => {
    show(<ItemsPage />);
    await screen.findByRole('link', { name: 'web' });
    screen.getByText(READ_ONLY);
    expect(screen.queryByRole('button', { name: CHANGES })).toBeNull();
  });

  it('shows an item without ways to change it', async () => {
    show(<ItemPage itemKey="web" />);
    await screen.findByRole('heading', { level: 1, name: 'web' });
    await screen.findByText(READ_ONLY);
    expect(screen.queryByRole('button', { name: CHANGES })).toBeNull();
  });
});
