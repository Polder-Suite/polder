import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { PolderApp } from '@polder/ui';
import { mockApi, type Reply } from '@polder/ui/testing';
import { OnCallMenu } from './Menu';
import { nav, routes, settings } from './routes';
import { alert, list, people, session } from './testing';

const NOT_TAKEN = 'GET /v1/alerts?status=triggered&limit=200';
const ACTIVE = 'GET /v1/incidents?status=open&limit=6';
const schedule = { id: 'payments', workspace: 'general', name: 'Payments', now: { person: 'noor', until: '2027-01-11T09:00:00Z' } };
const incident = { key: 'INC-3', title: 'Checkout is down', severity: 1, status: 'fixing', services: [] };

function show(others: Record<string, Reply> = {}, permissions = session.permissions) {
  const calls = mockApi({
    'GET /v1/session': { body: { ...session, permissions } },
    'GET /v1/people': people,
    'GET /v1/schedules': list(schedule),
    'GET /v1/escalation-policies': list(),
    'GET /v1/alerts?limit=1': list(alert),
    'GET /v1/alerts?status=open': list(alert),
    [NOT_TAKEN]: list(alert),
    [ACTIVE]: list(incident),
    ...others,
  });
  render(<PolderApp product="oncall" productName="On-call" nav={nav} menu={OnCallMenu} settings={settings} routes={routes} />);
  return calls;
}

describe('the menu of On-call', () => {
  it('counts the alerts nobody took, and shows incidents and who is on call', async () => {
    const calls = show();
    await screen.findByRole('link', { name: 'Alerts 1 not taken' });
    const active = await screen.findByRole('region', { name: 'Active incidents' });
    expect(within(active).getByRole('link', { name: /INC-3 ?Checkout is down/ }).getAttribute('href')).toBe('/incidents/INC-3');
    const now = await screen.findByRole('region', { name: 'On call now' });
    const who = await within(now).findByRole('link', { name: /Noor Bakker/ });
    expect(who.textContent).toMatch(/Payments, until /);
    expect(who.getAttribute('href')).toBe('/schedules/payments');
    expect(calls.filter((call) => call.path === '/v1/schedules')).toHaveLength(1);
  });

  it('updates the count when an alert is acknowledged on the page', async () => {
    const user = userEvent.setup();
    let taken = false;
    mockApi({
      'GET /v1/session': { body: session },
      'GET /v1/people': people,
      'GET /v1/schedules': list(),
      'GET /v1/escalation-policies': list(),
      'GET /v1/alerts?limit=1': list(alert),
      'GET /v1/alerts?status=open': list(alert),
      [NOT_TAKEN]: () => (taken ? list() : list(alert)),
      [ACTIVE]: list(),
      'POST /v1/alerts/alr_1/acknowledge': () => {
        taken = true;
        return { body: { ...alert, status: 'acknowledged', acknowledged_by: 'noor' } };
      },
    });
    render(<PolderApp product="oncall" productName="On-call" nav={nav} menu={OnCallMenu} settings={settings} routes={routes} />);
    await screen.findByRole('link', { name: 'Alerts 1 not taken' });
    await user.click(await screen.findByRole('button', { name: 'Acknowledge Payments fail' }));
    await screen.findByRole('link', { name: 'Alerts' });
  });

  it('leaves the page working when the menu cannot load', async () => {
    const down = { status: 500 };
    show({ [NOT_TAKEN]: down, [ACTIVE]: down, 'GET /v1/schedules': down });
    await screen.findByRole('link', { name: 'Payments fail' });
    screen.getByRole('link', { name: 'Alerts' });
    expect(screen.queryByRole('region', { name: /Active incidents|On call now/ })).toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('asks for nothing that the person may not see', async () => {
    const calls = show({}, ['alerts:read']);
    await screen.findByRole('link', { name: 'Payments fail' });
    await screen.findByRole('link', { name: 'Alerts 1 not taken' });
    expect(calls.some((call) => /incidents|schedules/.test(call.path))).toBe(false);
    expect(screen.queryByRole('link', { name: /Incidents|Schedules/ })).toBeNull();
  });
});
