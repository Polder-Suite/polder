import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { choose, mockApi, TEST_SESSION, WithWorkspaces, type Reply } from '@polder/ui/testing';
import { TokensPage, type Token } from './pages/TokensPage';

const MANAGER = { ...TEST_SESSION, permissions: ['people:read', 'people:write', 'accounts:write'] };
const PRODUCTS = [
  { id: 'work', name: 'Work', permissions: ['items:read', 'items:write', 'people:read'] },
  { id: 'docs', name: 'Docs', permissions: ['pages:read', 'people:read'] },
  { id: 'hub', name: 'Polder Hub', permissions: ['people:read', 'accounts:write'] },
];
const token = (name: string, more: Partial<Token> = {}): Token => ({
  id: `tok_${name}`,
  name,
  kind: 'person',
  person: 'noor',
  person_name: 'Noor Bakker',
  products: { work: ['people:read'] },
  made_by: 'noor',
  created_at: '2026-01-08T12:00:00Z',
  expires_at: '2099-01-08T12:00:00Z',
  last_used_at: null,
  workspace: null,
  ...more,
});
const listed = (items: Token[], workspaces: string[] = [], revoked: Token[] = []) => ({
  body: { items, revoked, next_cursor: null, products: PRODUCTS, service_workspaces: workspaces },
});

function show(
  tokens: () => Token[],
  routes: Record<string, Reply | (() => Reply)> = {},
  session = TEST_SESSION,
  workspaces: string[] = [],
) {
  const calls = mockApi({
    'GET /v1/workspaces': { body: { items: [{ key: 'web', name: 'Web shop', archived: false }], next_cursor: null } },
    'GET /v1/tokens': () => listed(tokens(), workspaces),
    ...routes,
  });
  render(
    <WithWorkspaces session={session}>
      <TokensPage />
    </WithWorkspaces>,
  );
  return calls;
}
const made = (name: string) => ({ status: 201, body: { secret: 'polder_abc', token: token(name) } });
const submit = () => screen.getAllByRole<HTMLButtonElement>('button', { name: 'Make token' }).at(-1)!;

describe('API tokens page', () => {
  it('shows what each token is and whether it still works', async () => {
    show(
      () => [
        token('script', { last_used_at: '2026-02-08T12:00:00Z' }),
        token('helper', { kind: 'agent', products: {}, expires_at: null }),
        token('ci', { kind: 'service', person: null, person_name: null, made_by: null, workspace: 'web' }),
        token('old', { expires_at: '2020-01-01T00:00:00Z' }),
      ],
      {},
      MANAGER,
    );
    await screen.findByRole('row', { name: /^script Noor Bakker Work: 1 permission/ });
    screen.getByRole('row', { name: /helper Agent for Noor Bakker Nothing.*Not used yet Never/ });
    await screen.findByRole('row', { name: /ci Service in Web shop.*on the command line/ });
    screen.getByRole('row', { name: /old.*Expired/ });
  });

  it('finds a token by its name and by who it acts as', async () => {
    const user = userEvent.setup();
    show(() => [token('script'), token('helper', { kind: 'agent' })], {}, MANAGER);
    await user.type(await screen.findByLabelText('Find a token'), 'agent for');
    screen.getByRole('rowheader', { name: 'helper' });
    expect(screen.queryByRole('rowheader', { name: 'script' })).toBeNull();
    await user.type(screen.getByLabelText('Find a token'), ' nobody');
    screen.getByText('No token has that in its name or in who it acts as.');
    expect(screen.queryByRole('table')).toBeNull();
  });

  it('makes one token for several products, and shows it once', async () => {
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
    // Not for who manages nothing.
    expect(screen.queryByRole('option', { name: /A service/ })).toBeNull();
    await user.type(screen.getByLabelText('Name'), 'Report');
    screen.getByText('Choose at least one product.');
    expect(submit().disabled).toBe(true);
    await user.click(screen.getByLabelText('Work'));
    await user.click(screen.getByLabelText('Docs'));
    await user.click(submit());
    const shown = await screen.findByLabelText<HTMLInputElement>('Token');
    expect(shown.value).toBe('polder_abc');
    expect(document.activeElement).toBe(shown);
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({
      name: 'Report',
      kind: 'person',
      products: { work: ['items:read', 'people:read'], docs: ['pages:read', 'people:read'] },
      expires_in_days: 90,
    });
    await user.click(screen.getByRole('button', { name: 'Copy token' }));
    await screen.findByText('Copied.');
    expect(await navigator.clipboard.readText()).toBe('polder_abc');
    await user.click(screen.getByRole('button', { name: 'Done' }));
    expect(screen.queryByDisplayValue('polder_abc')).toBeNull();
    screen.getByRole('rowheader', { name: 'Report' });
  });

  it('makes a token of a service for one workspace, with chosen permissions', async () => {
    const user = userEvent.setup();
    const calls = show(() => [], { 'PUT /v1/tokens': made('ci') }, MANAGER, ['web']);
    await user.click(await screen.findByRole('button', { name: 'Make token' }));
    await user.type(screen.getByLabelText('Name'), 'ci');
    await choose(user, screen.getByLabelText('Who uses it?'), 'A service, such as a CI pipeline');
    await user.click(screen.getByLabelText('Work'));
    await choose(user, screen.getByLabelText('What may it do?'), 'Choose from a list');
    // No accounts for a service.
    expect(screen.queryByLabelText('accounts:write')).toBeNull();
    await user.click(screen.getByLabelText('items:read'));
    await user.click(screen.getByLabelText('people:read'));
    screen.getByText('Choose at least one permission in Work.');
    expect(submit().disabled).toBe(true);
    await user.click(screen.getByLabelText('items:write'));
    await choose(user, screen.getByLabelText('Stops working after'), 'Never');
    await user.click(submit());
    await screen.findByLabelText('Token');
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({
      name: 'ci',
      kind: 'service',
      products: { work: ['items:write'] },
      expires_in_days: 'never',
      workspace: 'web',
    });
  });

  it('keeps the form when making fails, and loads the list again', async () => {
    const user = userEvent.setup();
    const calls = show(() => [], {
      'PUT /v1/tokens': { status: 409, body: { code: 'name_taken', title: 'Name taken', fix: 'Choose another' } },
    });
    await user.click(await screen.findByRole('button', { name: 'Make token' }));
    await user.click(screen.getByLabelText('Work'));
    await user.type(screen.getByLabelText('Name'), 'Report{Enter}');
    expect((await screen.findByRole('alert')).textContent).toContain('Name taken');
    expect(screen.getByLabelText<HTMLInputElement>('Name').value).toBe('Report');
    // Once for the page, and again after the refusal.
    await waitFor(() => expect(calls.filter((call) => call.method === 'GET' && call.path === '/v1/tokens')).toHaveLength(2));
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

  it('renames a token', async () => {
    const user = userEvent.setup();
    let tokens = [token('script')];
    const calls = show(() => tokens, {
      'PATCH /v1/tokens/tok_script': () => {
        tokens = [token('deploy', { id: 'tok_script' })];
        return { body: tokens[0] };
      },
    });
    await user.click(await screen.findByRole('button', { name: 'Rename script' }));
    await user.clear(screen.getByLabelText('Name'));
    await user.type(screen.getByLabelText('Name'), 'deploy{Enter}');
    await screen.findByRole('rowheader', { name: 'deploy' });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(calls.find((call) => call.method === 'PATCH')!.body).toEqual({ name: 'deploy' });
  });

  it('regenerates your own token, and shows the new secret once', async () => {
    const user = userEvent.setup();
    const mine = token('script', { person: TEST_SESSION.person.key });
    const calls = show(() => [mine, token('theirs', { person: 'someone-else' })], {
      'PUT /v1/tokens/tok_script/secret': { body: { secret: 'polder_new', token: mine } },
    });
    await screen.findByRole('button', { name: 'Regenerate script' });
    // A new secret would act as someone else.
    expect(screen.queryByRole('button', { name: 'Regenerate theirs' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Regenerate script' }));
    expect(calls.some((call) => call.method === 'PUT')).toBe(false);
    await user.click(screen.getByRole('button', { name: 'Regenerate token' }));
    expect((await screen.findByLabelText<HTMLInputElement>('Token')).value).toBe('polder_new');
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({ expires_in_days: 90 });
    await user.click(screen.getByRole('button', { name: 'Done' }));
    expect(screen.queryByDisplayValue('polder_new')).toBeNull();
  });

  it('lists revoked tokens apart, without actions', async () => {
    mockApi({
      'GET /v1/workspaces': { body: { items: [], next_cursor: null } },
      'GET /v1/tokens': listed([], [], [token('old', { revoked_at: '2026-02-08T12:00:00Z' })]),
    });
    render(
      <WithWorkspaces session={TEST_SESSION}>
        <TokensPage />
      </WithWorkspaces>,
    );
    await screen.findByRole('table', { name: 'Revoked' });
    screen.getByRole('rowheader', { name: 'old' });
    screen.getByText('There are no active tokens');
    expect(screen.queryByRole('button', { name: /old/ })).toBeNull();
  });
});
