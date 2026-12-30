import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { WithSession, mockApi } from '@polder/ui/testing';
import { describe, expect, it } from 'vitest';
import { alert, list, people, readOnly, session } from '../testing';
import { AlertPage } from './AlertPage';

const queued = {
  at: '2027-01-04T13:00:01Z',
  kind: 'page_queued',
  person: 'eva',
  details: { step: 1, notify: ['push', 'call'] },
};
const api = (value: object = alert, extra: Parameters<typeof mockApi>[0] = {}) =>
  mockApi({
    'GET /v1/people': people,
    'GET /v1/alerts/alr_1': { body: value },
    'GET /v1/alerts/alr_1/timeline': list(queued),
    'GET /v1/incidents?alert=alr_1': list(),
    ...extra,
  });
const show = (as = session) =>
  render(
    <WithSession session={as}>
      <AlertPage id="alr_1" />
    </WithSession>,
  );

describe('Alert page', () => {
  it('says that a page is queued, not that someone was paged', async () => {
    api();
    show();
    await screen.findByText('A page for Eva Smit is queued (step 1, push and call). Nothing has been sent.');
  });

  it('links only web addresses', async () => {
    api({
      ...alert,
      links: ['https://grafana.example/d/1', 'javascript:alert(1)', 'data:text/html,x', 'ftp://host/a'],
    });
    show();
    const link = await screen.findByRole('link', { name: 'https://grafana.example/d/1' });
    expect(link.getAttribute('rel')).toBe('noopener noreferrer');
    for (const text of ['javascript:alert(1)', 'data:text/html,x', 'ftp://host/a']) {
      expect(screen.getByText(text).closest('a')).toBeNull();
    }
  });

  it('pages the next person only after a confirmation', async () => {
    const calls = api(alert, { 'POST /v1/alerts/alr_1/escalate': { body: alert } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Page the next person now' }));
    expect(calls.some((call) => call.method === 'POST')).toBe(false);
    await userEvent.click(screen.getByRole('button', { name: 'Page now' }));
    expect(calls.some((call) => call.path === '/v1/alerts/alr_1/escalate')).toBe(true);
  });

  it('shows who got the alert when two people acknowledge at once', async () => {
    let current: object = alert;
    api(alert, {
      'GET /v1/alerts/alr_1': () => ({ body: current }),
      'POST /v1/alerts/alr_1/acknowledge': () => {
        current = {
          ...alert,
          status: 'acknowledged',
          acknowledged_by: 'eva',
          acknowledged_at: '2027-01-04T13:01:00Z',
          next_step_at: null,
        };
        return { body: current };
      },
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Acknowledge' }));
    await screen.findByText('Eva Smit got this alert first.');
    screen.getByRole('heading', { name: 'Eva Smit has it' });
    expect(screen.queryByRole('button', { name: 'Page the next person now' })).toBeNull();
  });

  it('shows why an action did not work', async () => {
    api(alert, {
      'POST /v1/alerts/alr_1/resolve': { status: 403, body: { title: 'No permission', fix: 'Ask for it' } },
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Resolve' }));
    expect((await screen.findByRole('alert')).textContent).toContain('No permission');
  });

  it('has no actions without the permission', async () => {
    api();
    show(readOnly);
    await screen.findByRole('heading', { name: 'Payments fail' });
    expect(screen.queryByRole('button')).toBeNull();
  });
});
