import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { mockApi, TEST_SESSION, WithSession, type Reply, choose } from '@polder/ui/testing';
import { ALL, list, writes } from '../testing';
import { ServicePage } from './ServicePage';

// The owner and the name come from a source. Only the description was set by hand.
const web = {
  key: 'web',
  name: 'web-prod-1',
  description: 'The shop',
  owner: 'storefront',
  missing: false,
  set_by_hand: { name: null, description: 'The shop', owner: null },
  sources: [{ source: 'aws', missing: false, seen_at: '2027-01-04T10:00:00Z' }],
  depends_on: ['ledger'],
};
const found = (body: unknown, version = 1): Reply => ({ body, headers: { ETag: `"${version}"` } });
const item = (key: string, name = key) => ({ key, name, description: null, owner: null, missing: false });

function routes(more: Parameters<typeof mockApi>[0] = {}) {
  return mockApi({
    'GET /v1/services/web': found(web),
    'GET /v1/services/web/impact?direction=up&depth=20': {
      body: { items: [{ key: 'app', depth: 1, owner: null, known_from: 'traffic' }] },
    },
    'GET /v1/services/web/impact?direction=down&depth=20': {
      body: { items: [{ key: 'ledger', depth: 1, owner: 'storefront', known_from: 'declared' }] },
    },
    'GET /v1/changes?service=web&limit=5': list(),
    'GET /v1/teams': list(
      { key: 'orders', name: 'Orders', members: [] },
      { key: 'storefront', name: 'Storefront', members: ['noor'] },
    ),
    'GET /v1/people': list({ id: 'per_1', key: 'noor', name: 'Noor Bakker', email: null }),
    'GET /v1/services?limit=200': list(item('web'), item('ledger'), item('search'), item('mail')),
    ...more,
  });
}

const show = (permissions = ALL, products: typeof TEST_SESSION.products = []) =>
  render(
    <WithSession session={{ ...TEST_SESSION, permissions, products }}>
      <ServicePage serviceKey="web" />
    </WithSession>,
  );

const open = async (user: ReturnType<typeof userEvent.setup>, name: string) =>
  user.click(await screen.findByRole('button', { name }));

describe('Service page', () => {
  it('shows the owner, the neighbours both ways and how they are known', async () => {
    routes();
    show();
    await screen.findByRole('heading', { level: 1, name: 'web-prod-1' });
    await screen.findByText('Noor Bakker');
    const map = await screen.findByRole('group', { name: 'Direct neighbours of web' });
    expect(within(map).getByRole('link', { name: /app/ }).getAttribute('href')).toBe('/services/app');
    within(map).getByText('Seen in traffic');
    within(map).getByRole('link', { name: 'ledger' });
    screen.getByText('Declared');
  });

  it('links to the alerts of the service when there is an On-call', async () => {
    routes();
    const { unmount } = show();
    await screen.findByRole('heading', { level: 1 });
    expect(screen.queryByRole('link', { name: 'See alerts in On-call' })).toBeNull();
    unmount();

    show(ALL, [{ key: 'on-call', name: 'On-call', description: 'Alerts', url: 'https://on-call.example' }]);
    const link = await screen.findByRole('link', { name: 'See alerts in On-call' });
    expect(link.getAttribute('href')).toBe('https://on-call.example/?service=web');
  });

  it('saves only what was set by hand or changed, so that sources keep the rest', async () => {
    const user = userEvent.setup();
    const calls = routes({ 'PUT /v1/services/web': found(web, 2) });
    show();
    await open(user, 'Edit');
    const name = screen.getByLabelText<HTMLInputElement>('Name');
    expect(name.value).toBe('');
    screen.getByText('Leave empty to follow the sources. They say: web-prod-1');
    expect(screen.getByLabelText('Owner team').textContent).toBe('Follow the sources: Storefront');

    await user.type(name, 'Web shop');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    const [put] = writes(calls);
    expect(put!.body).toEqual({ name: 'Web shop', description: 'The shop' });
    expect(put!.headers['If-Match']).toBe('"1"');
  });

  it('lets a hand-set field follow the sources again, and sends nothing when nothing changed', async () => {
    const user = userEvent.setup();
    const calls = routes({ 'PUT /v1/services/web': found(web, 2) });
    show();
    await open(user, 'Edit');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(writes(calls)).toHaveLength(0);

    await open(user, 'Edit');
    await user.clear(screen.getByLabelText('Description'));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(writes(calls)[0]!.body).toEqual({});
  });

  it('explains a 412, keeps what was typed and saves on top of the new values', async () => {
    const user = userEvent.setup();
    let version = 1;
    const calls = routes({
      'GET /v1/services/web': () =>
        version === 1
          ? found(web)
          : found({ ...web, set_by_hand: { name: null, description: 'Theirs', owner: 'orders' } }, 2),
      'PUT /v1/services/web': (call) => {
        if (call.headers['If-Match'] === '"2"') return found(web, 3);
        version = 2;
        return { status: 412, body: { code: 'changed_by_someone_else', title: 'Changed', fix: 'Read again' } };
      },
    });
    show();
    await open(user, 'Edit');
    await user.type(screen.getByLabelText('Name'), 'Web shop');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Someone else changed this service while you were editing.');
    expect(screen.getByLabelText<HTMLInputElement>('Name').value).toBe('Web shop');
    expect(screen.getByLabelText<HTMLTextAreaElement>('Description').value).toBe('Theirs');

    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(writes(calls)[1]!.body).toEqual({ name: 'Web shop', description: 'Theirs', owner: 'orders' });
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('keeps the form open and says which team is unknown', async () => {
    const user = userEvent.setup();
    routes({
      'PUT /v1/services/web': {
        status: 400,
        body: { code: 'invalid', title: 'There is no team orders', fix: 'Create it first' },
      },
    });
    show();
    await open(user, 'Edit');
    await choose(user, screen.getByLabelText('Owner team'), 'orders');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect((await screen.findByRole('alert')).textContent).toContain('There is no team orders');
    screen.getByRole('dialog');
  });

  it('keeps a dependency that someone else added while the form was open', async () => {
    const user = userEvent.setup();
    let depends_on = ['ledger'];
    const calls = routes({
      'GET /v1/services/web': () => found({ ...web, depends_on }),
      'PUT /v1/services/web/dependencies': { body: { depends_on: [] } },
    });
    show();
    await open(user, 'Edit dependencies');
    await user.click(await screen.findByRole('checkbox', { name: 'search' }));
    await user.click(screen.getByRole('checkbox', { name: 'ledger' }));
    expect(screen.queryByRole('checkbox', { name: 'web' })).toBeNull();
    depends_on = ['ledger', 'mail'];
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(writes(calls)[0]!.body).toEqual({ depends_on: ['mail', 'search'] });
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
      'POST /v1/services/web/changes': { status: 201, body: {} },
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

  it('says when the service does not exist', async () => {
    routes({ 'GET /v1/services/web': { status: 404, body: { title: 'There is no service web', fix: 'x' } } });
    show();
    await screen.findByRole('heading', { name: 'There is no service web' });
  });
});
