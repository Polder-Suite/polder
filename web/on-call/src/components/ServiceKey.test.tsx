import { matchPath } from '@polder/ui';
import { mockApi, WithSession } from '@polder/ui/testing';
import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { AlertPage } from '../pages/AlertPage';
import { AlertsPage } from '../pages/AlertsPage';
import { IncidentPage } from '../pages/IncidentPage';
import { alert, list, people, readOnly } from '../testing';
import { catalogHref } from './ServiceKey';

const CATALOG = 'https://catalog.example';
const catalog = { key: 'catalog', name: 'Catalog', description: 'Services', url: CATALOG };
const incident = {
  key: 'INC-1',
  title: 'Payments fail',
  severity: 2,
  status: 'investigating',
  services: ['checkout-api'],
  declared_at: '2027-01-04T13:00:00Z',
  declared_by: 'noor',
  alerts: [],
  follow_ups: [],
};
const pages = {
  'the alert page': <AlertPage id="alr_1" />,
  'the alert list': <AlertsPage />,
  'the incident page': <IncidentPage incidentKey="INC-1" />,
};

function show(page: React.ReactNode, products = [catalog]) {
  mockApi({
    'GET /v1/people': people,
    'GET /v1/schedules': list(),
    'GET /v1/escalation-policies': list(),
    'GET /v1/alerts?limit=1': list(alert),
    'GET /v1/alerts?status=open': list(alert),
    'GET /v1/alerts/alr_1': { body: alert },
    'GET /v1/alerts/alr_1/timeline': list(),
    'GET /v1/incidents?alert=alr_1': list(),
    'GET /v1/incidents/INC-1': { body: incident },
    'GET /v1/incidents/INC-1/timeline': list(),
  });
  render(<WithSession session={{ ...readOnly, products }}>{page}</WithSession>);
}

describe('the key of a service', () => {
  it.each(Object.entries(pages))('links to Catalog on %s', async (_, page) => {
    show(page);
    const link = await screen.findByRole('link', { name: 'checkout-api' });
    expect(link.getAttribute('href')).toBe(`${CATALOG}/services/checkout-api`);
    expect(link.parentElement!.closest('a, button')).toBeNull();
  });

  it.each(Object.entries(pages))('is plain text without Catalog on %s', async (_, page) => {
    show(page, []);
    await screen.findByText(/checkout-api/);
    expect(screen.queryByRole('link', { name: 'checkout-api' })).toBeNull();
  });

  it.each([
    '//evil.example',
    'https://evil.example/',
    '@evil.example',
    '../x',
    '..\\x',
    'a b?c#d',
    'javascript:alert(1)',
    '%2e%2e',
    'api.v2',
    'café',
  ])('stays one part of the path: %s', (service) => {
    const url = new URL(catalogHref(CATALOG, service)!);
    expect(url.origin).toBe(CATALOG);
    expect(url.search + url.hash).toBe('');
    // What the page of the service in Catalog gets.
    expect(matchPath('/services/:key', url.pathname)).toEqual({ key: service });
    // The server of Catalog answers a path with a dot as a file.
    expect(url.pathname).not.toContain('.');
  });

  it.each(['', '.', '..'])('is no link when it would leave the path: "%s"', (service) => {
    expect(catalogHref(CATALOG, service)).toBeNull();
  });
});
