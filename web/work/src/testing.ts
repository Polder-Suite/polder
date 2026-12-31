/** Answers that the tests of more than one page need. */
import { mockApi, TEST_SESSION, type Call, type Reply } from '@polder/ui/testing';
import type { Board, Card } from './board';
import type { Cycle, Item, Project } from './data';

export const list = (...items: unknown[]): Reply => ({ body: { items, next_cursor: null } });
/** What a person changed. Copying the workspaces from Hub is not that. */
export const writes = (calls: Call[]) => calls.filter((call) => call.method !== 'GET' && call.path !== '/v1/hub/refresh');

export const ALL = ['items:read', 'items:write', 'projects:read', 'projects:write', 'people:read'];
export const SESSION = { ...TEST_SESSION, permissions: ALL };

export const PAY: Project = {
  key: 'PAY',
  name: 'Payments',
  workspace: 'general',
  version: 1,
  statuses: [
    { id: 'sts_todo', name: 'To do', group: 'todo' },
    { id: 'sts_doing', name: 'In progress', group: 'doing' },
    { id: 'sts_done', name: 'Done', group: 'done' },
  ],
};

export const CYCLE: Cycle = {
  id: 'cyc_24',
  project: 'PAY',
  name: 'Sprint 24',
  goal: 'Fewer failed payments.',
  starts_on: '2027-01-04',
  ends_on: '2027-01-15',
  state: 'active',
  completed_at: null,
  version: 2,
};

export function item(number: number, more: Partial<Item> = {}): Item {
  return {
    key: `PAY-${number}`,
    project: 'PAY',
    workspace: 'general',
    type: 'task',
    title: `Item ${number}`,
    description: null,
    priority: 'medium',
    assignee: null,
    services: [],
    cycle: CYCLE.id,
    status: 'To do',
    status_id: 'sts_todo',
    status_group: 'todo',
    created_by: 'noor',
    created_actor: 'person',
    created_at: '2027-01-04T10:00:00Z',
    updated_at: '2027-01-04T10:00:00Z',
    version: 1,
    ...more,
  };
}

export function board(columns: Card[][]): Board {
  return {
    project: { key: 'PAY', name: 'Payments', version: 1 },
    cycle: CYCLE.id,
    columns: PAY.statuses.map((status, index) => {
      const items = (columns[index] ?? []).map((card) => ({
        ...card,
        status: status.name,
        status_id: status.id,
        status_group: status.group,
      }));
      return { ...status, items, total: items.length, more: false };
    }),
  };
}

export const BOARD = 'GET /v1/projects/PAY/board?cycle=cyc_24';

export function mockWork(routes: Parameters<typeof mockApi>[0] = {}) {
  return mockApi({
    'GET /v1/people?limit=200': list(),
    'GET /v1/people': list(
      { id: 'per_1', key: 'noor', name: 'Noor Bakker', email: null },
      { id: 'per_2', key: 'eva', name: 'Eva Smit', email: null },
    ),
    'GET /v1/projects?limit=200': list(PAY),
    'GET /v1/projects/PAY/cycles': list(CYCLE),
    ...routes,
  });
}
