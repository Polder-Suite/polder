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
  default: false,
  steps: [{ after_minutes: 0, schedule: 'payments', notify: ['push'] }],
};
const WORKSPACES = list(
  { key: 'general', name: 'General', archived: false },
  { key: 'web', name: 'Web', archived: false },
);

function show(page: ReactNode) {
  const calls = mockApi({
    'GET /v1/workspaces': WORKSPACES,
    'GET /v1/people': people,
    'GET /v1/people?workspace=web': list({ key: 'eva', name: 'Eva Smit' }),
    'GET /v1/schedules': list(
      { id: 'payments', ...rotation },
      { id: 'site', ...rotation, name: 'Site', workspace: 'web' },
    ),
    'GET /v1/escalation-policies': list({ id: 'other', ...policy, default: true, workspace: 'web' }),
    'GET /v1/escalation-policies/payments': { body: policy, headers: { ETag: '"2"' } },
    'PUT /v1/escalation-policies/payments': { body: policy },
    'PUT /v1/schedules/site': { body: rotation },
    'PUT /v1/schedules/new-one': { body: rotation },
  });
  render(<WithWorkspaces session={session}>{page}</WithWorkspaces>);
  return () => calls.find((call) => call.method === 'PUT')?.body as Record<string, unknown> | undefined;
}

describe('On-call in one workspace', () => {
  it('makes a new schedule in the workspace you are in, without asking', async () => {
    const user = userEvent.setup();
    localStorage.setItem('polder.workspace.Acme', 'web');
    const put = show(
      <RotationForm rotation={{ ...rotation, workspace: undefined }} etag={null} taken={[]} onSaved={() => {}} onCancel={() => {}} />,
    );
    await user.type(await screen.findByLabelText('Key'), '{Control>}a{/Control}new-one');
    expect(screen.queryByRole('combobox', { name: /^Workspace/ })).toBeNull();
    await user.click(screen.getByRole('button', { name: /^Save/ }));
    await waitFor(() => expect(put()).toMatchObject({ workspace: 'web' }));
  });

  it('offers for a rota only the members of its workspace', async () => {
    const user = userEvent.setup();
    show(<RotationForm id="site" rotation={{ ...rotation, workspace: 'web' } as typeof rotation} etag={'"3"'} taken={[]} onSaved={() => {}} onCancel={() => {}} />);
    await user.click(await screen.findByRole('combobox', { name: 'Add a person' }));
    await screen.findByRole('option', { name: 'Eva Smit' });
    expect(screen.queryByRole('option', { name: /Noor/ })).toBeNull();
  });

  it('says who has left the workspace and is still paged', async () => {
    mockApi({
      'GET /v1/workspaces': WORKSPACES,
      'GET /v1/people': people,
      'GET /v1/escalation-policies': list(),
      'GET /v1/schedules': list(),
      'GET /v1/escalation-policies/payments': { body: { ...policy, not_members: ['eva'] }, headers: { ETag: '"2"' } },
    });
    render(
      <WithWorkspaces session={session}>
        <PolicyPage id="payments" />
      </WithWorkspaces>,
    );
    await screen.findByText('Not a member of this workspace anymore: Eva Smit.');
  });

  it('keeps what exists where it is when it is saved', async () => {
    const user = userEvent.setup();
    const put = show(<RotationForm id="site" rotation={rotation} etag={'"3"'} taken={[]} onSaved={() => {}} onCancel={() => {}} />);
    await user.click(await screen.findByRole('button', { name: /^Save/ }));
    await waitFor(() => expect(put()).toBeDefined());
    expect(put()).not.toHaveProperty('workspace');
  });

  it('offers only the schedules of the workspace of a policy, and its own default', async () => {
    const user = userEvent.setup();
    show(<PolicyPage id="payments" />);
    await user.click(await screen.findByRole('button', { name: 'Edit policy' }));
    await user.click(screen.getByRole('combobox', { name: 'Who is paged' }));
    screen.getByRole('option', { name: 'Schedule: Payments' });
    expect(screen.queryByRole('option', { name: /Site/ })).toBeNull();
    // The default of another workspace does not count here.
    screen.getByText('For every service without a policy.');
  });

  it('moves a policy with everything else as it was, and goes along', async () => {
    const user = userEvent.setup();
    const put = show(<PolicyPage id="payments" />);
    await user.click(await screen.findByRole('button', { name: 'Move to another workspace' }));
    await choose(user, screen.getByRole('combobox', { name: /To which workspace/ }), 'web');
    await user.click(screen.getByRole('button', { name: 'Move' }));
    await waitFor(() => expect(put()).toEqual({ ...policy, workspace: 'web' }));
    await waitFor(() => expect(localStorage.getItem('polder.workspace.Acme')).toBe('web'));
  });
});
