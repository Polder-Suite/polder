/** Answers that the tests of more than one page need. */
import type { Call, Reply } from '@polder/ui/testing';

export const list = (...items: unknown[]): Reply => ({ body: { items, next_cursor: null } });

export const ALL = [
  'services:read',
  'services:write',
  'changes:write',
  'teams:read',
  'teams:write',
  'people:read',
  'people:write',
  'accounts:write',
];

/** What a person changed. Copying the workspaces from Hub is not that. */
export const writes = (calls: Call[]) => calls.filter((call) => call.method !== 'GET' && call.path !== '/v1/hub/refresh');
