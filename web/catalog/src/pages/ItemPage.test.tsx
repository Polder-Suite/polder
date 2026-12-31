import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { mockApi, TEST_SESSION, WithSession, WithWorkspaces, type Reply, choose } from '@polder/ui/testing';
import { ALL, list, writes } from '../testing';
import { ItemPage } from './ItemPage';

// The name, the owner, the kind and one property come from a source.
const web = {
  key: 'web',
  name: 'web-prod-1',
  description: 'The shop',
  owner: 'storefront',
  kind: 'service',
  properties: { region: 'eu', replicas: 3 },
  lifecycle: 'live',
  missing: false,
  set_by_hand: {
    name: null,
    description: 'The shop',
    owner: null,
    kind: null,
    properties: { replicas: 3 },
    lifecycle: 'live',
  },
  sources: [{ source: 'aws', missing: false, seen_at: '2027-01-04T10:00:00Z' }],
  relations: [
    { type: 'needs', item: 'ledger', known_from: 'declared', source: null },
    { type: 'needs', item: 'ledger', known_from: 'traffic', source: 'mesh' },
    { type: 'runs_on', item: 'box', known_from: 'found', source: 'aws' },
  ],
  incoming: [{ type: 'part_of', item: 'worker', known_from: 'declared', source: null }],
};
const retired = { ...web, lifecycle: 'retired', set_by_hand: { ...web.set_by_hand, lifecycle: 'retired' } };
const found = (body: unknown, version = 1): Reply => ({ body, headers: { ETag: `"${version}"` } });
const item = (key: string) => ({ key, name: key });

function routes(more: Parameters<typeof mockApi>[0] = {}) {
  return mockApi({
    'GET /v1/items/web': found(web),
    'GET /v1/items/web/impact?direction=up&depth=20': {
      body: { items: [{ key: 'app', kind: 'service', depth: 1, owner: null, known_from: 'traffic' }] },
    },
    'GET /v1/items/web/impact?direction=down&depth=20': {
      body: { items: [{ key: 'box', kind: 'server', depth: 1, owner: 'storefront', known_from: 'found' }] },
    },
    'GET /v1/changes?service=web&limit=5': list(),
    'GET /v1/teams': list(
      { key: 'orders', name: 'Orders', members: [] },
      { key: 'storefront', name: 'Storefront', members: ['noor'] },
    ),
    'GET /v1/people': list({ id: 'per_1', key: 'noor', name: 'Noor Bakker', email: null }),
    'GET /v1/items?limit=200': list(item('web'), item('ledger'), item('search'), item('box')),
    ...more,
  });
}

const show = (permissions = ALL, products: typeof TEST_SESSION.products = []) =>
  render(
    <WithSession session={{ ...TEST_SESSION, permissions, products }}>
      <ItemPage itemKey="web" />
    </WithSession>,
  );

const open = async (user: ReturnType<typeof userEvent.setup>, name: string) =>
  user.click(await screen.findByRole('button', { name }));

describe('Item page', () => {
  it('shows the details and the relations both ways in plain words', async () => {
    routes();
    show();
    await screen.findByRole('heading', { level: 1, name: 'web-prod-1' });
    await screen.findByText('Noor Bakker');
    screen.getByText('region');
    screen.getByText('eu');
    const needs = screen.getByRole('list', { name: 'Needs' });
    within(needs).getByText('Declared, seen in traffic by mesh');
    within(screen.getByRole('list', { name: 'Runs on' })).getByText('Found by aws');
    const parts = screen.getByRole('list', { name: 'Has parts' });
    expect(within(parts).getByRole('link').getAttribute('href')).toBe('/items/worker');
    const map = await screen.findByRole('group', { name: 'Direct neighbours of web' });
    within(map).getByText('Seen in traffic');
    within(screen.getByRole('list', { name: 'What it depends on' })).getByText('Server');
  });

  it('links to the alerts of a service when there is an On-call', async () => {
    routes();
    const { unmount } = show();
    await screen.findByRole('heading', { level: 1 });
    expect(screen.queryByRole('link', { name: 'See alerts in On-call' })).toBeNull();
    unmount();

    show(ALL, [{ key: 'on-call', name: 'On-call', description: 'Alerts', url: 'https://on-call.example' }]);
    const link = await screen.findByRole('link', { name: 'See alerts in On-call' });
    expect(link.getAttribute('href')).toBe('https://on-call.example/?service=web');
  });

  it('moves to another workspace without setting anything else by hand', async () => {
    const user = userEvent.setup();
    const calls = routes({
      'GET /v1/workspaces': list(
        { key: 'general', name: 'General', archived: false },
        { key: 'shop', name: 'Shop', archived: false },
      ),
      'GET /v1/items/web': found({ ...web, workspace: 'general' }),
      'PUT /v1/items/web': found({ ...web, workspace: 'shop' }, 2),
    });
    render(
      <WithWorkspaces session={{ ...TEST_SESSION, permissions: ALL }}>
        <ItemPage itemKey="web" />
      </WithWorkspaces>,
    );
    await user.click(await screen.findByRole('button', { name: 'Move to another workspace' }));
    // What it is related to stays behind, so those relations go, and that is said first.
    screen.getByText(/Its relations are removed, with: ledger, box, worker./);
    await choose(user, screen.getByRole('combobox', { name: /To which workspace/ }), 'shop');
    await user.click(screen.getByRole('button', { name: 'Move' }));
    await waitFor(() => expect(writes(calls)).toHaveLength(1));
    // The screen goes along.
    await waitFor(() => expect(localStorage.getItem('polder.workspace.Acme')).toBe('shop'));
    expect(writes(calls)[0]!.body).toEqual({
      workspace: 'shop',
      description: 'The shop',
      properties: { replicas: 3 },
      lifecycle: 'live',
    });
  });

  it('saves only what was set by hand or changed, so that sources keep the rest', async () => {
    const user = userEvent.setup();
    const calls = routes({ 'PUT /v1/items/web': found(web, 2) });
    show();
    await open(user, 'Edit');
    const name = screen.getByLabelText<HTMLInputElement>('Name');
    expect(name.value).toBe('');
    screen.getByText('Leave empty to follow the sources. They say: web-prod-1');
    expect(screen.getByLabelText('Kind').textContent).toBe('Follow the sources: Service');
    screen.getByText(/From the sources: region: eu\./);
    // Sources' properties are not fields, so they cannot be saved by accident.
    expect(screen.queryByLabelText('region')).toBeNull();

    await user.type(name, 'Web shop');
    await user.click(screen.getByRole('button', { name: 'Add property' }));
    await user.type(screen.getByLabelText('Property name'), 'criticality');
    await user.type(screen.getByLabelText('Value'), 'high');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    const [put] = writes(calls);
    expect(put!.body).toEqual({
      name: 'Web shop',
      description: 'The shop',
      lifecycle: 'live',
      // The number stays a number.
      properties: { replicas: 3, criticality: 'high' },
    });
    expect(put!.headers['If-Match']).toBe('"1"');
  });

  it('changes the kind and lifecycle, removes a property, and sends nothing when nothing changed', async () => {
    const user = userEvent.setup();
    const calls = routes({ 'PUT /v1/items/web': found(web, 2) });
    show();
    await open(user, 'Edit');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(writes(calls)).toHaveLength(0);

    await open(user, 'Edit');
    await choose(user, screen.getByLabelText('Kind'), 'database');
    await choose(user, screen.getByLabelText('Lifecycle'), 'retired');
    await user.click(screen.getByRole('button', { name: 'Remove replicas' }));
    await user.clear(screen.getByLabelText('Description'));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(writes(calls)[0]!.body).toEqual({ kind: 'database', lifecycle: 'retired', properties: {} });
  });

  it('explains a 412, keeps what was typed and saves on top of the new values', async () => {
    const user = userEvent.setup();
    let version = 1;
    const theirs = { name: null, description: 'Theirs', owner: 'orders', kind: null, properties: { a: 'b' }, lifecycle: 'live' };
    const calls = routes({
      'GET /v1/items/web': () => (version === 1 ? found(web) : found({ ...web, set_by_hand: theirs }, 2)),
      'PUT /v1/items/web': (call) => {
        if (call.headers['If-Match'] === '"2"') return found(web, 3);
        version = 2;
        return { status: 412, body: { code: 'changed_by_someone_else', title: 'Changed', fix: 'Read again' } };
      },
    });
    show();
    await open(user, 'Edit');
    await user.type(screen.getByLabelText('Name'), 'Web shop');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Someone else changed this item while you were editing.');
    expect(screen.getByLabelText<HTMLInputElement>('Name').value).toBe('Web shop');

    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(writes(calls)[1]!.body).toEqual({
      name: 'Web shop',
      description: 'Theirs',
      owner: 'orders',
      lifecycle: 'live',
      properties: { a: 'b' },
    });
  });

  it('edits declared relations by type, on top of what is saved now', async () => {
    const user = userEvent.setup();
    let relations = web.relations;
    const calls = routes({
      'GET /v1/items/web': () => found({ ...web, relations }),
      'PUT /v1/items/web/relations': { body: { relations: [] } },
    });
    show();
    await open(user, 'Edit relations');
    // Seen by a source is not declared, so it is not ticked.
    const box = await screen.findByRole<HTMLInputElement>('checkbox', { name: 'box' });
    expect(box.checked).toBe(false);
    await user.click(box);
    await choose(user, screen.getByLabelText('Type of relation'), 'needs');
    await user.click(screen.getByRole('checkbox', { name: 'ledger' }));
    expect(screen.queryByRole('checkbox', { name: 'web' })).toBeNull();
    relations = [...web.relations, { type: 'stored_in', item: 'search', known_from: 'declared', source: null }];
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(writes(calls)[0]!.body).toEqual({
      relations: [
        { type: 'stored_in', item: 'search' },
        { type: 'runs_on', item: 'box' },
      ],
    });
  });

  it('deletes a retired item only after a confirmation', async () => {
    const user = userEvent.setup();
    const gone = { ...retired, sources: [{ ...web.sources[0], missing: true }] };
    const calls = routes({
      'GET /v1/items/web': found(gone, 4),
      'DELETE /v1/items/web': { status: 204 },
    });
    show();
    await open(user, 'Delete');
    expect(writes(calls)).toHaveLength(0);
    await user.click(screen.getByRole('button', { name: 'Delete item' }));
    const [sent] = writes(calls);
    expect([sent!.method, sent!.headers['If-Match']]).toEqual(['DELETE', '"4"']);
    expect(window.location.pathname).toBe('/items');
  });

  it('says that a retired item is still seen, and offers no delete', async () => {
    routes({ 'GET /v1/items/web': found(retired) });
    show();
    await screen.findByText('Retired, but still seen.');
    expect(screen.queryByRole('button', { name: 'Delete' })).toBeNull();
  });

  it('records a change, and only web addresses become links', async () => {
    const user = userEvent.setup();
    const change = (id: string, title: string, url: string) => ({
      id,
      service: 'web',
      at: '2027-01-04T10:00:00Z',
      title,
      version: null,
      url,
    });
    const calls = routes({
      'GET /v1/changes?service=web&limit=5': list(
        change('1', 'Good', 'https://example.com/pr/1'),
        change('2', 'Bad', 'javascript:alert(1)'),
        change('3', 'Relative', '/v1/session'),
      ),
      'POST /v1/items/web/changes': { status: 201, body: {} },
    });
    show();
    const link = await screen.findByRole('link', { name: /Open link for Good/ });
    expect(link.getAttribute('rel')).toBe('noopener noreferrer');
    expect(screen.queryByRole('link', { name: /for Bad|for Relative/ })).toBeNull();
    screen.getByText('javascript:alert(1)');

    await open(user, 'Record a change');
    await user.type(screen.getByLabelText('What changed'), 'New checkout');
    await user.type(screen.getByLabelText('Version (optional)'), 'v2');
    await user.click(screen.getByRole('button', { name: 'Record change' }));
    const [post] = writes(calls);
    expect(post!.body).toEqual({ title: 'New checkout', version: 'v2' });
    expect(post!.headers['Idempotency-Key']).toBeTruthy();
  });

  it('has no buttons to change things without the permissions', async () => {
    routes();
    show(['services:read', 'teams:read', 'people:read']);
    await screen.findByRole('group', { name: 'Direct neighbours of web' });
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('says when the item does not exist', async () => {
    routes({ 'GET /v1/items/web': { status: 404, body: { title: 'There is no item web', fix: 'x' } } });
    show();
    await screen.findByRole('heading', { name: 'There is no item web' });
  });
});
