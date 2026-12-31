import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { WithSession, mockApi, choose } from '@polder/ui/testing';
import { describe, expect, it } from 'vitest';
import { list, people, readOnly, session } from '../testing';
import { PoliciesPage } from './PoliciesPage';
import { PolicyPage } from './PolicyPage';

const policy = {
  name: 'Payments',
  services: ['checkout-api'],
  default: true,
  steps: [{ after_minutes: 0, person: 'noor', notify: ['push'] }],
};
const api = (extra: Parameters<typeof mockApi>[0] = {}) =>
  mockApi({
    'GET /v1/people': people,
    'GET /v1/schedules': list(),
    'GET /v1/escalation-policies': list({ id: 'payments', ...policy }),
    'GET /v1/escalation-policies/payments': { body: policy, headers: { ETag: '"2"' } },
    'GET /v1/on-call?service=checkout-api': {
      body: {
        service: 'checkout-api',
        policy: 'payments',
        steps: [{ after_minutes: 0, person: 'noor', until: null }],
      },
    },
    ...extra,
  });
const show = (as = session) =>
  render(
    <WithSession session={as}>
      <PolicyPage id="payments" />
    </WithSession>,
  );

describe('Policy page', () => {
  it('checks the steps before sending, and shows what the server refuses', async () => {
    const user = userEvent.setup();
    const calls = api({
      'PUT /v1/escalation-policies/payments': {
        status: 409,
        body: { title: 'The service ledger already uses another policy', fix: 'Remove it there first' },
      },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Edit policy' }));
    await user.click(screen.getByRole('button', { name: 'Add a step' }));
    const minutes = screen.getAllByLabelText('Minutes after the alert starts')[1]!;
    await user.clear(minutes);
    await user.type(minutes, '0');
    await user.click(screen.getAllByRole('checkbox', { name: 'Push' })[1]!);
    await user.click(screen.getByRole('button', { name: 'Save policy' }));
    screen.getByText('Use more than 0, the wait of the step before this one.');
    screen.getByText('Choose who is paged.');
    screen.getByText('Choose at least one way to notify.');
    expect(calls.some((call) => call.method === 'PUT')).toBe(false);

    await user.clear(minutes);
    await user.type(minutes, '5');
    await choose(user, screen.getAllByLabelText('Who is paged')[1]!, 'person:eva');
    await user.click(screen.getAllByRole('checkbox', { name: 'Call' })[1]!);
    await user.click(screen.getByRole('button', { name: 'Save policy' }));
    expect((await screen.findByRole('alert')).textContent).toContain('already uses another policy');
    const put = calls.find((call) => call.method === 'PUT')!;
    expect(put.headers['If-Match']).toBe('"2"');
    expect(put.body).toEqual({
      ...policy,
      steps: [policy.steps[0], { after_minutes: 5, person: 'eva', notify: ['call'] }],
    });
  });

  it('explains that someone else saved first', async () => {
    api({ 'PUT /v1/escalation-policies/payments': { status: 412, body: { title: 'Changed', fix: 'Read' } } });
    show();
    await userEvent.click(await screen.findByRole('button', { name: 'Edit policy' }));
    await userEvent.click(screen.getByRole('button', { name: 'Save policy' }));
    await screen.findByText('Someone else changed this policy.');
    screen.getByRole('button', { name: 'Load their version' });
  });

  it('says who would be paged now', async () => {
    api();
    show(readOnly);
    await screen.findByText('For', { exact: false, selector: 'p' });
    expect((await screen.findAllByText('Noor Bakker')).length).toBeGreaterThan(0);
    expect(screen.queryByRole('button', { name: 'Edit policy' })).toBeNull();
  });

  it('warns when there is no default policy', async () => {
    mockApi({
      'GET /v1/people': people,
      'GET /v1/schedules': list(),
      'GET /v1/escalation-policies': list({ id: 'payments', ...policy, default: false }),
    });
    render(
      <WithSession session={session}>
        <PoliciesPage />
      </WithSession>,
    );
    await screen.findByText('There is no default policy.');
  });
});
