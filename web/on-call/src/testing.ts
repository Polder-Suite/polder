/** What the page tests share. */
import { TEST_SESSION } from '@polder/ui/testing';

export const session = {
  ...TEST_SESSION,
  permissions: [
    'events:write',
    'alerts:read',
    'alerts:write',
    'people:read',
    'people:write',
    'accounts:write',
    'schedules:read',
    'schedules:write',
    'policies:read',
    'policies:write',
    'incidents:read',
    'incidents:write',
  ],
};

export const readOnly = {
  ...TEST_SESSION,
  permissions: ['alerts:read', 'people:read', 'schedules:read', 'policies:read', 'incidents:read'],
};

export const list = (...items: unknown[]) => ({ body: { items, next_cursor: null } });

export const people = list(
  { id: 'per_1', key: 'noor', name: 'Noor Bakker', email: null },
  { id: 'per_2', key: 'eva', name: 'Eva Smit', email: null },
);

export const alert = {
  id: 'alr_1',
  service: 'checkout-api',
  status: 'triggered',
  severity: 4,
  title: 'Payments fail',
  details: { value: '12%' },
  links: [] as string[],
  event_count: 1,
  triggered_at: '2027-01-04T13:00:00Z',
  acknowledged_at: null as string | null,
  acknowledged_by: null as string | null,
  resolved_at: null,
  next_step_at: '2027-01-04T13:05:00Z' as string | null,
};
