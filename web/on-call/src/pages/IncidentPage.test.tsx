import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { WithSession, mockApi } from '@polder/ui/testing';
import { describe, expect, it } from 'vitest';
import { alert, list, people, readOnly, session } from '../testing';
import { AlertPage } from './AlertPage';
import { IncidentPage } from './IncidentPage';

const incident = {
  key: 'INC-1',
  title: 'Checkout payments failing',
  severity: 2,
  status: 'investigating',
  services: ['checkout-api'],
  from_alert: null,
  declared_at: '2027-01-04T13:00:00Z',
  declared_by: 'noor',
  declared_actor: 'person',
  resolved_at: null,
  lead: 'noor',
  investigator: null,
  communication: null,
  alerts: [],
  follow_ups: [],
};
const entry = {
  id: 'ent_1',
  at: '2027-01-04T13:00:00Z',
  source: 'incident',
  kind: 'update',
  person: 'eva',
  actor: 'agent',
  details: { text: 'Looking at v213', audience: 'public' },
  corrects: null,
};
const api = (extra: Parameters<typeof mockApi>[0] = {}) =>
  mockApi({
    'GET /v1/people': people,
    'GET /v1/incidents/INC-1': { body: incident },
    'GET /v1/incidents/INC-1/timeline': list(entry),
    ...extra,
  });
const show = (as = session) =>
  render(
    <WithSession session={as}>
      <IncidentPage incidentKey="INC-1" />
    </WithSession>,
  );

describe('Incident page', () => {
  it('says that an agent wrote it and that public goes nowhere', async () => {
    api();
    show();
    await screen.findByText('An agent for Eva Smit wrote a public update (published nowhere).');
    await userEvent.selectOptions(screen.getByLabelText('Audience'), 'public');
    screen.getByText('Nothing is published.');
  });

  it('keeps what was typed when posting fails, and sends it again', async () => {
    let fail = true;
    const calls = api({
      'POST /v1/incidents/INC-1/updates': () =>
        fail ? { status: 500, body: { title: 'Broken', fix: 'Try again' } } : { status: 201, body: entry },
    });
    show();
    const field = await screen.findByLabelText<HTMLTextAreaElement>('Update');
    await userEvent.type(field, 'Rolled back');
    await userEvent.selectOptions(screen.getByLabelText('Status'), 'monitoring');
    await userEvent.click(screen.getByRole('button', { name: 'Post update' }));
    await screen.findByText('Broken.');
    expect(field.value).toBe('Rolled back');
    fail = false;
    await userEvent.click(screen.getByRole('button', { name: 'Post update' }));
    const posts = calls.filter((call) => call.method === 'POST');
    expect(posts[1]!.body).toEqual({ text: 'Rolled back', status: 'monitoring', audience: 'internal' });
    expect(posts[1]!.headers['Idempotency-Key']).toBe(posts[0]!.headers['Idempotency-Key']);
    expect(field.value).toBe('');
  });

  it('corrects with a new entry', async () => {
    const calls = api({ 'POST /v1/incidents/INC-1/updates': { status: 201, body: entry } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: /^Correct the entry/ }));
    await userEvent.type(screen.getByLabelText('Update'), 'It was v212');
    await userEvent.click(screen.getByRole('button', { name: 'Post update' }));
    expect(calls.find((call) => call.method === 'POST')!.body).toMatchObject({ corrects: 'ent_1' });
  });

  it('asks why before resolving, and keeps the reason when closed', async () => {
    const calls = api({ 'POST /v1/incidents/INC-1/resolve': { body: incident } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Resolve' }));
    await userEvent.click(screen.getByRole('button', { name: 'Resolve incident' }));
    expect(calls.some((call) => call.method === 'POST')).toBe(false);
    await userEvent.type(screen.getByLabelText('Why is it resolved?'), 'Rolled back');
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(screen.getByRole('button', { name: 'Resolve' }));
    await userEvent.click(screen.getByRole('button', { name: 'Resolve incident' }));
    expect(calls.find((call) => call.method === 'POST')!.body).toEqual({ text: 'Rolled back', audience: 'internal' });
  });

  it('has no forms without the permission', async () => {
    api();
    show(readOnly);
    await screen.findByRole('heading', { name: 'Checkout payments failing' });
    expect(screen.queryByLabelText('Update')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Resolve' })).toBeNull();
    expect(screen.queryByRole('button', { name: /^Change/ })).toBeNull();
  });
});

describe('Declaring from an alert', () => {
  const page = () =>
    render(
      <WithSession session={session}>
        <AlertPage id="alr_1" />
      </WithSession>,
    );
  const routes = {
    'GET /v1/people': people,
    'GET /v1/alerts/alr_1': { body: alert },
    'GET /v1/alerts/alr_1/timeline': list(),
  };

  it('links to the incident that exists', async () => {
    mockApi({ ...routes, 'GET /v1/incidents?alert=alr_1': list(incident) });
    page();
    await screen.findByRole('link', { name: 'Open INC-1' });
    expect(screen.queryByRole('button', { name: 'Declare incident' })).toBeNull();
  });

  it('names the incident that someone else just declared', async () => {
    const calls = mockApi({
      ...routes,
      'GET /v1/incidents?alert=alr_1': list(),
      'POST /v1/incidents': {
        status: 409,
        body: { code: 'incident_exists', title: 'INC-7 is already open for this alert', fix: 'Add to it' },
      },
    });
    page();
    await userEvent.click(await screen.findByRole('button', { name: 'Declare incident' }));
    await userEvent.click(screen.getAllByRole('button', { name: 'Declare incident' })[1]!);
    await screen.findByRole('link', { name: 'Open INC-7' });
    expect(calls.find((call) => call.method === 'POST')!.body).toMatchObject({
      title: 'Payments fail',
      severity: 4,
      from_alert: 'alr_1',
    });
  });
});
