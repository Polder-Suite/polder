import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { PolderApp } from './shell/PolderApp';
import { choose, mockApi, TEST_SESSION, WithSession, WithWorkspaces, type Reply } from './testing';
import { TokensPage, type Token } from './TokensPage';

const MANAGER = { ...TEST_SESSION, permissions: ['people:read', 'people:write', 'accounts:write'] };
const token = (name: string, more: Partial<Token> = {}): Token => ({
  id: `tok_${name}`,
  name,
  kind: 'person',
  person: 'noor',
  person_name: 'Noor Bakker',
  permissions: ['people:read'],
  made_by: 'noor',
  created_at: '2026-01-08T12:00:00Z',
  expires_at: '2099-01-08T12:00:00Z',
  last_used_at: null,
  ...more,
});

function show(tokens: () => Token[], routes: Record<string, Reply | (() => Reply)> = {}, session = TEST_SESSION) {
  const calls = mockApi({
    'GET /v1/tokens': () => ({ body: { items: tokens(), next_cursor: null } }),
    ...routes,
  });
  render(
    <WithSession session={session}>
      <TokensPage />
    </WithSession>,
  );
  return calls;
}
const made = (name: string) => ({ status: 201, body: { secret: 'polder_abc', token: token(name) } });

describe('API tokens page', () => {
  it('shows what each token is and whether it still works', async () => {
    show(
      () => [
        token('script', { last_used_at: '2026-02-08T12:00:00Z' }),
        token('helper', { kind: 'agent', permissions: [], expires_at: null }),
        token('ci', { kind: 'service', person: null, person_name: null, made_by: null }),
        token('old', { expires_at: '2020-01-01T00:00:00Z' }),
      ],
      {},
      MANAGER,
    );
    await screen.findByRole('row', { name: /^script Noor Bakker 1 permission/ });
    screen.getByRole('row', { name: /helper Agent for Noor Bakker None left.*Not used yet Never/ });
    screen.getByRole('row', { name: /ci Service.*on the command line/ });
    screen.getByRole('row', { name: /old.*Expired/ });
  });

  it('makes a token that can only look, and shows it once', async () => {
    const user = userEvent.setup();
    let tokens: Token[] = [];
    const calls = show(() => tokens, {
      'PUT /v1/tokens': () => {
        tokens = [token('Report')];
        return made('Report');
      },
    });
    await screen.findByText('There are no tokens yet');
    await user.click(screen.getByRole('button', { name: 'Make token' }));
    expect(document.activeElement).toBe(screen.getByLabelText('Name'));
    screen.getByText(/Never has more than you/);
    // Not without the permission to manage accounts.
    expect(screen.queryByRole('option', { name: /A service/ })).toBeNull();
    await user.type(screen.getByLabelText('Name'), 'Report{Enter}');
    const shown = await screen.findByLabelText<HTMLInputElement>('Token');
    expect(shown.value).toBe('polder_abc');
    expect(document.activeElement).toBe(shown);
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({
      name: 'Report',
      kind: 'person',
      permissions: ['people:read'],
      expires_in_days: 90,
    });
    await user.click(screen.getByRole('button', { name: 'Copy token' }));
    await screen.findByText('Copied.');
    expect(await navigator.clipboard.readText()).toBe('polder_abc');
    await user.click(screen.getByRole('button', { name: 'Done' }));
    expect(screen.queryByDisplayValue('polder_abc')).toBeNull();
    screen.getByRole('rowheader', { name: 'Report' });
  });

  it('lets someone choose permissions, but no accounts for a service', async () => {
    const user = userEvent.setup();
    const calls = show(() => [], { 'PUT /v1/tokens': made('ci') }, MANAGER);
    await user.click(await screen.findByRole('button', { name: 'Make token' }));
    await user.type(screen.getByLabelText('Name'), 'ci');
    await choose(user, screen.getByLabelText('What may it do?'), 'Choose from a list');
    await user.click(screen.getByLabelText('accounts:write'));
    await choose(user, screen.getByLabelText('Who uses it?'), 'A service, such as a CI pipeline');
    expect(screen.queryByLabelText('accounts:write')).toBeNull();
    screen.getByText(/Sees and can change everything in the organisation./);
    await user.click(screen.getByLabelText('people:read'));
    screen.getByText('Choose at least one permission.');
    expect(screen.getAllByRole<HTMLButtonElement>('button', { name: 'Make token' }).at(-1)!.disabled).toBe(true);
    await user.click(screen.getByLabelText('people:write'));
    await choose(user, screen.getByLabelText('Stops working after'), 'Never');
    await user.click(screen.getAllByRole('button', { name: 'Make token' }).at(-1)!);
    await screen.findByLabelText('Token');
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({
      name: 'ci',
      kind: 'service',
      permissions: ['people:write'],
      expires_in_days: 'never',
    });
  });

  it('makes a token of a service for the workspace you are in, where you may', async () => {
    const user = userEvent.setup();
    const ci = token('ci', { kind: 'service', person: null, person_name: null, workspace: 'web' });
    const calls = mockApi({
      'GET /v1/workspaces': { body: { items: [{ key: 'web', name: 'Web shop', archived: false }], next_cursor: null } },
      'GET /v1/tokens': { body: { items: [ci], next_cursor: null, service_workspaces: ['web'] } },
      'PUT /v1/tokens': made('deploy'),
    });
    render(
      <WithWorkspaces session={TEST_SESSION}>
        <TokensPage />
      </WithWorkspaces>,
    );
    await screen.findByRole('row', { name: /ci Service in Web shop/ });
    await user.click(screen.getByRole('button', { name: 'Make token' }));
    await user.type(screen.getByLabelText('Name'), 'deploy');
    await screen.findByText(/Never has more than you/);
    await choose(user, screen.getByLabelText('Who uses it?'), 'A service, such as a CI pipeline');
    screen.getByText(/Sees and can change only what is in Web shop, the workspace you are in./);
    await user.click(screen.getAllByRole('button', { name: 'Make token' }).at(-1)!);
    await screen.findByLabelText('Token');
    expect(calls.find((call) => call.method === 'PUT')!.body).toMatchObject({ kind: 'service', workspace: 'web' });
  });

  it('keeps the form when making fails, and loads the list again', async () => {
    const user = userEvent.setup();
    const calls = show(() => [], {
      'PUT /v1/tokens': { status: 409, body: { code: 'name_taken', title: 'Name taken', fix: 'Choose another' } },
    });
    await user.click(await screen.findByRole('button', { name: 'Make token' }));
    await user.type(screen.getByLabelText('Name'), 'Report{Enter}');
    expect((await screen.findByRole('alert')).textContent).toContain('Name taken');
    expect(screen.getByLabelText<HTMLInputElement>('Name').value).toBe('Report');
    // Once for the page, once for the dialog, and again after the refusal.
    await waitFor(() => expect(calls.filter((call) => call.method === 'GET')).toHaveLength(3));
  });

  it('revokes after a confirmation, and explains a refusal', async () => {
    const user = userEvent.setup();
    let tokens = [token('script')];
    let refuse = true;
    const calls = show(() => tokens, {
      'DELETE /v1/tokens/tok_script': () => {
        if (refuse) return { status: 403, body: { title: 'This needs more', fix: 'Ask someone else' } };
        tokens = [];
        return { status: 204 };
      },
    });
    await user.click(await screen.findByRole('button', { name: 'Revoke script' }));
    // The safe choice has the focus.
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Cancel' }));
    expect(calls.some((call) => call.method === 'DELETE')).toBe(false);
    await user.click(screen.getByRole('button', { name: 'Revoke token' }));
    expect((await screen.findByRole('alert')).textContent).toContain('This needs more');
    refuse = false;
    await user.click(screen.getByRole('button', { name: 'Revoke token' }));
    await screen.findByText('There are no tokens yet');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('is under Settings, in every product, and keeps the focus on the page', async () => {
    const user = userEvent.setup();
    let tokens = [token('script')];
    mockApi({
      'GET /v1/setup': { body: { needed: false } },
      'GET /v1/session': { body: TEST_SESSION },
      'GET /v1/tokens': () => ({ body: { items: tokens, next_cursor: null } }),
      'DELETE /v1/tokens/tok_script': () => {
        tokens = [];
        return { status: 204 };
      },
    });
    window.history.replaceState(null, '', '/');
    render(<PolderApp product="catalog" productName="Catalog" nav={[]} routes={[]} />);
    await user.click(await screen.findByRole('button', { name: 'Your account, Noor Bakker' }));
    expect(screen.queryByRole('link', { name: 'API tokens' })).toBeNull();
    await user.click(screen.getByRole('link', { name: 'Settings' }));
    await screen.findByRole('heading', { name: 'API tokens' });
    expect(screen.getByRole('link', { name: 'API tokens' }).getAttribute('aria-current')).toBe('page');
    await user.click(await screen.findByRole('button', { name: 'Revoke script' }));
    await user.click(screen.getByRole('button', { name: 'Revoke token' }));
    await screen.findByText('There are no tokens yet');
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole('main')));
  });
});
