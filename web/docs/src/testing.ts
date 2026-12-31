/** Answers that the tests of more than one page need. */
import { mockApi, TEST_SESSION, type Call, type Reply } from '@polder/ui/testing';
import type { FullPage, Space, Suggestion } from './data';

export const list = (...items: unknown[]): Reply => ({ body: { items, next_cursor: null } });
export const writes = (calls: Call[]) => calls.filter((call) => call.method !== 'GET');

export const ALL = ['pages:read', 'pages:write', 'spaces:read', 'spaces:write', 'people:read'];
export const SESSION = { ...TEST_SESSION, product: 'Polder Docs', permissions: ALL };

export const PAYMENTS: Space = {
  key: 'payments',
  name: 'Payments',
  description: null,
  agents_edit_directly: false,
  version: 1,
};

export function page(more: Partial<FullPage> = {}): FullPage {
  return {
    id: 'pag_1',
    space: 'payments',
    title: 'Card payments failing',
    parent: null,
    position: 0,
    kind: 'page',
    services: [],
    revision: 1,
    created_by: 'noor',
    created_actor: 'person',
    created_at: '2027-01-04T10:00:00Z',
    updated_by: 'noor',
    updated_actor: 'person',
    updated_at: '2027-01-04T10:00:00Z',
    archived_at: null,
    link: '/pages/pag_1',
    body: 'Intro\n\n## Check\n\nLook.\n\n## Roll back\n\nRun it.\n',
    sections: [
      { heading: 'Check', level: 2, anchor: 'check' },
      { heading: 'Roll back', level: 2, anchor: 'roll-back' },
    ],
    ...more,
  };
}

export const found = (body: FullPage): Reply => ({ body, headers: { ETag: `"rev-${body.revision}"` } });

export function suggestion(more: Partial<Suggestion> = {}): Suggestion {
  return {
    id: 'sug_1',
    page: 'pag_1',
    page_title: 'Card payments failing',
    space: 'payments',
    revision: 1,
    edits: [{ find: 'Page the Platform team', replace: 'Page the Payments team' }],
    note: 'Payments owns this',
    state: 'open',
    person: 'eva',
    actor: 'agent',
    created_at: '2027-01-04T11:00:00Z',
    decided_by: null,
    decided_at: null,
    decision_note: null,
    accepted_revision: null,
    ...more,
  };
}

export function mockDocs(routes: Parameters<typeof mockApi>[0] = {}) {
  return mockApi({
    'GET /v1/people': list(
      { id: 'per_1', key: 'noor', name: 'Noor Bakker', email: null },
      { id: 'per_2', key: 'eva', name: 'Eva Smit', email: null },
    ),
    'GET /v1/spaces?limit=200': list(PAYMENTS),
    'GET /v1/spaces/payments/tree': {
      body: { items: [{ id: 'pag_1', title: 'Card payments failing', kind: 'page', link: '/pages/pag_1', children: [] }] },
    },
    'GET /v1/pages/pag_1': found(page()),
    'GET /v1/pages/pag_1/suggestions?state=open&limit=200': list(),
    ...routes,
  });
}
