import { render, screen } from '@testing-library/react';
import { mockApi, WithWorkspaces } from '@polder/ui/testing';
import type { ReactNode } from 'react';
import { describe, expect, it } from 'vitest';
import { AlertPage } from './pages/AlertPage';
import { AlertsPage } from './pages/AlertsPage';
import { alert, list, people, session } from './testing';

/** A member of the organisation who is not in the workspace of the alert. */
const member = { ...session, permissions: session.permissions.filter((one) => one !== 'accounts:write') };
const WEB = { key: 'web', name: 'Web', archived: false, private: false, can_change: false };
const inWeb = { ...alert, workspace: 'web' };
const queued = (person: string) => ({
  at: '2027-01-04T13:00:01Z',
  kind: 'page_queued',
  person,
  details: { step: 1, notify: ['push'] },
});
const READ_ONLY = /You can read this, but not change it. An admin of/;

function show(page: ReactNode, paged: string, shown: object = inWeb) {
  mockApi({
    'GET /v1/workspaces': list(WEB),
    'GET /v1/people': people,
    'GET /v1/schedules': list(),
    'GET /v1/escalation-policies': list(),
    'GET /v1/alerts?limit=1&workspace=web': list(),
    'GET /v1/alerts?status=open&workspace=web': list(shown),
    'GET /v1/alerts/alr_1': { body: shown },
    'GET /v1/alerts/alr_1/timeline': list(queued(paged)),
    'GET /v1/incidents?alert=alr_1': list(),
  });
  render(<WithWorkspaces session={member}>{page}</WithWorkspaces>);
}

describe('On-call for someone who can only read', () => {
  it('shows an alert without any action, and says who can add you', async () => {
    show(<AlertPage id="alr_1" />, 'eva');
    await screen.findByText(READ_ONLY);
    screen.getByRole('heading', { name: 'Payments fail' });
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('lets whoever was paged handle the alert', async () => {
    show(<AlertPage id="alr_1" />, 'noor');
    await screen.findByRole('button', { name: 'Acknowledge' });
    screen.getByRole('button', { name: 'Page the next person now' });
    screen.getByRole('button', { name: 'Resolve' });
    expect(screen.queryByText(READ_ONLY)).toBeNull();
  });

  it('does not offer an incident for an alert whose workspace you may not know', async () => {
    show(<AlertPage id="alr_1" />, 'noor', { ...alert, workspace: null });
    await screen.findByRole('button', { name: 'Resolve' });
    expect(screen.queryByRole('button', { name: 'Declare incident' })).toBeNull();
  });

  it('offers acknowledging in the list only to whoever was paged', async () => {
    show(<AlertsPage />, 'noor');
    await screen.findByRole('button', { name: 'Acknowledge Payments fail' });
    expect(screen.queryByRole('button', { name: /test/i })).toBeNull();
  });

  it('leaves the list without actions for someone who was not paged', async () => {
    show(<AlertsPage />, 'eva');
    await screen.findByRole('link', { name: /Payments fail/ });
    await screen.findByText(READ_ONLY);
    expect(screen.queryByRole('button', { name: /Acknowledge|Resolve|test/i })).toBeNull();
  });
});
