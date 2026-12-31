import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockApi, WithWorkspaces } from '@polder/ui/testing';
import { describe, expect, it } from 'vitest';
import { list, session } from '../testing';
import { Elsewhere } from './Elsewhere';

const workspaces = list(
  { key: 'general', name: 'General', archived: false },
  { key: 'payments', name: 'Payments', archived: false },
);
const ALERTS = 'GET /v1/alerts?status=open&limit=200';
const INCIDENTS = 'GET /v1/incidents?status=open&limit=200';
const in_ = (...all: (string | null)[]) => all.map((workspace) => ({ workspace }));

function show(routes: Parameters<typeof mockApi>[0], choice = 'payments') {
  localStorage.setItem('polder.workspace.Acme', choice);
  const calls = mockApi({ 'GET /v1/workspaces': workspaces, ...routes });
  render(
    <WithWorkspaces session={session}>
      <Elsewhere />
    </WithWorkspaces>,
  );
  return calls;
}

describe('What is open in other workspaces', () => {
  it('counts every page, without what has no workspace, and shows everything on a click', async () => {
    const user = userEvent.setup();
    show({
      [ALERTS]: { body: { items: in_('general', 'payments', null), next_cursor: 'a b' } },
      [`${ALERTS}&cursor=a%20b`]: list(...in_('general')),
      [INCIDENTS]: list(...in_('general', null)),
    });
    const alerts = await screen.findByRole('link', { name: '2 open alerts' });
    screen.getByRole('link', { name: '1 active incident' });
    await user.click(alerts);
    await waitFor(() => expect(screen.queryByText('In other workspaces:')).toBeNull());
    expect(localStorage.getItem('polder.workspace.Acme')).toBe('');
  });

  it('says that there are more when it stops counting', async () => {
    show({ [ALERTS]: { body: { items: in_('general'), next_cursor: 'x' } }, [`${ALERTS}&cursor=x`]: { body: { items: in_('general'), next_cursor: 'x' } }, [INCIDENTS]: list() });
    await screen.findByRole('link', { name: '5+ open alerts' });
  });

  it('is silent when there is nothing elsewhere', async () => {
    const calls = show({ [ALERTS]: list(...in_('payments', null)), [INCIDENTS]: list() });
    await waitFor(() => expect(calls.filter((call) => call.path.includes('status=open'))).toHaveLength(2));
    expect(screen.queryByText('In other workspaces:')).toBeNull();
  });

  it('says when it could not check', async () => {
    show({ [ALERTS]: { status: 503, body: { title: 'Not ready' } }, [INCIDENTS]: list() });
    await screen.findByText('Could not check for alerts and incidents in other workspaces.');
  });

  it('counts nothing under all workspaces', async () => {
    const calls = show({}, '');
    await waitFor(() => expect(calls.some((call) => call.path === '/v1/workspaces')).toBe(true));
    expect(calls.some((call) => call.path.includes('status=open'))).toBe(false);
  });
});
