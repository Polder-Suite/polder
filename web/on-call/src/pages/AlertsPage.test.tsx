import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { WithSession, mockApi } from '@polder/ui/testing';
import { describe, expect, it } from 'vitest';
import { alert, list, people, readOnly, session } from '../testing';
import { AlertsPage } from './AlertsPage';

const policy = { id: 'payments', name: 'Payments', services: ['checkout-api'], default: true, steps: [] };
const ready = {
  'GET /v1/people': people,
  'GET /v1/schedules': list(),
  'GET /v1/escalation-policies': list(policy),
  'GET /v1/alerts?limit=1': list(alert),
};
const show = (as = session) =>
  render(
    <WithSession session={as}>
      <AlertsPage />
    </WithSession>,
  );

describe('Alerts page', () => {
  it('says who got an alert when someone else was first', async () => {
    let current = { ...alert };
    mockApi({
      ...ready,
      'GET /v1/alerts?status=open': () => list(current),
      'POST /v1/alerts/alr_1/acknowledge': () => {
        current = { ...alert, status: 'acknowledged', acknowledged_by: 'eva' };
        return { body: current };
      },
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Acknowledge Payments fail' }));
    await screen.findByText('Eva Smit got this alert first.');
    await screen.findByText('Acknowledged by Eva Smit');
    expect(screen.queryByRole('button', { name: /^Acknowledge / })).toBeNull();
    screen.getByText('SEV 4');
  });

  it('says that nothing is wrong, and hides the first steps when all is set up', async () => {
    mockApi({ ...ready, 'GET /v1/alerts?status=open': list() });
    show();
    await screen.findByRole('heading', { name: 'Nothing is wrong' });
    expect(screen.queryByText('Nobody gets paged yet')).toBeNull();
  });

  it('shows only the first steps that are not done', async () => {
    mockApi({
      ...ready,
      'GET /v1/escalation-policies': list(),
      'GET /v1/alerts?limit=1': list(),
      'GET /v1/alerts?status=open': list(),
    });
    show();
    const steps = (await screen.findByRole('heading', { name: 'Nobody gets paged yet' })).parentElement!;
    expect(within(steps).queryByText('Add the people who take turns.')).toBeNull();
    within(steps).getByRole('link', { name: 'Make a schedule' });
    within(steps).getByRole('link', { name: 'Make a policy' });
    within(steps).getByRole('button', { name: 'Send test alert now' });
  });

  it('loads more with the cursor', async () => {
    mockApi({
      ...ready,
      'GET /v1/alerts?status=open': { body: { items: [alert], next_cursor: 'alr_1' } },
      'GET /v1/alerts?status=open&cursor=alr_1': list({ ...alert, id: 'alr_0', title: 'Older' }),
    });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Load more' }));
    await screen.findByRole('link', { name: 'Older' });
    expect(screen.queryByRole('button', { name: 'Load more' })).toBeNull();
  });

  it('shows the warning when a test alert pages nobody', async () => {
    const user = userEvent.setup();
    const calls = mockApi({
      ...ready,
      'GET /v1/alerts?status=open': list(),
      'POST /v1/events': {
        status: 202,
        body: { alert_id: 'alr_9', result: 'created', warning: 'Nobody is paged: there is no policy' },
      },
    });
    show();
    await user.click(screen.getByRole('button', { name: 'Send a test alert' }));
    const field = within(screen.getByRole('dialog')).getByRole('combobox', { name: 'Service' });
    await user.clear(field);
    await user.type(field, 'ledger');
    await user.click(screen.getByRole('button', { name: 'Send' }));
    await screen.findByText('Nobody is paged: there is no policy.');
    screen.getByRole('link', { name: 'Open the alert' });
    expect(calls.find((call) => call.method === 'POST')!.body).toEqual({
      action: 'trigger',
      service: 'ledger',
      title: 'Test alert',
      severity: 3,
    });
  });

  it('shows the error when the alerts cannot be loaded', async () => {
    mockApi({ ...ready, 'GET /v1/alerts?status=open': { status: 503, body: { title: 'Not ready', fix: 'Wait' } } });
    show();
    expect((await screen.findByRole('alert')).textContent).toContain('Not ready');
  });

  it('takes the service from the address', async () => {
    window.history.replaceState(null, '', '/?service=checkout-api');
    mockApi({ ...ready, 'GET /v1/alerts?status=open&service=checkout-api': list(alert) });
    show();
    await screen.findByRole('link', { name: 'Payments fail' });
    window.history.replaceState(null, '', '/');
  });

  it('has no actions without the permissions', async () => {
    mockApi({ ...ready, 'GET /v1/alerts?status=open': list(alert) });
    show(readOnly);
    await screen.findByRole('link', { name: 'Payments fail' });
    expect(screen.queryByRole('button', { name: /Acknowledge|test alert/ })).toBeNull();
  });
});
