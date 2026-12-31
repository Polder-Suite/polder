import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { choose, mockApi, WithWorkspaces } from '@polder/ui/testing';
import type { ReactNode } from 'react';
import { describe, expect, it } from 'vitest';
import { RotationForm } from './components/RotationForm';
import { PolicyPage } from './pages/PolicyPage';
import { list, people, session } from './testing';

const rotation = {
  name: 'Payments',
  workspace: 'general',
  time_zone: 'Europe/Amsterdam',
  starts_on: '2027-01-04',
  handoff_time: '09:00:00',
  shift_days: 7,
  people: ['noor'],
};
const policy = {
  name: 'Payments',
  workspace: 'general',
  services: ['checkout-api'],
  default: true,
  steps: [{ after_minutes: 0, person: 'noor', notify: ['push'] }],
};

function show(page: ReactNode) {
  const calls = mockApi({
    'GET /v1/workspaces': list(
      { key: 'general', name: 'General', archived: false },
      { key: 'web', name: 'Web', archived: false },
    ),
    'GET /v1/people': people,
    'GET /v1/schedules': list(),
    'GET /v1/escalation-policies': list({ id: 'payments', ...policy }),
    'GET /v1/escalation-policies/payments': { body: policy, headers: { ETag: '"2"' } },
    'PUT /v1/escalation-policies/payments': { body: policy },
    'PUT /v1/schedules/payments': { body: rotation },
  });
  render(<WithWorkspaces session={session}>{page}</WithWorkspaces>);
  return () => calls.find((call) => call.method === 'PUT')?.body as Record<string, unknown> | undefined;
}

const form = (id?: string) => (
  <RotationForm id={id} rotation={rotation} etag={'"3"'} taken={[]} onSaved={() => {}} onCancel={() => {}} />
);
const field = () => screen.findByRole('combobox', { name: /^Workspace/ });
const save = (user: ReturnType<typeof userEvent.setup>) => user.click(screen.getByRole('button', { name: /^Save/ }));

describe('Moving to another workspace', () => {
  it('leaves out the workspace of a schedule that stays where it is', async () => {
    const user = userEvent.setup();
    const put = show(form('payments'));
    await field();
    await save(user);
    await waitFor(() => expect(put()).toBeDefined());
    expect(put()).not.toHaveProperty('workspace');
  });

  it('sends the new workspace of a schedule with everything else', async () => {
    const user = userEvent.setup();
    const put = show(form('payments'));
    await choose(user, await field(), 'web');
    await save(user);
    await waitFor(() => expect(put()).toEqual({ ...rotation, workspace: 'web' }));
  });

  it('sends the new workspace of a policy with everything else', async () => {
    const user = userEvent.setup();
    const put = show(<PolicyPage id="payments" />);
    await user.click(await screen.findByRole('button', { name: 'Edit policy' }));
    await choose(user, await field(), 'web');
    await save(user);
    await waitFor(() => expect(put()).toEqual({ ...policy, workspace: 'web' }));
  });
});
