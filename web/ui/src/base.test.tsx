import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from './api';
import { appPath, basePath, isAppLink, serverOrigin, serverUrl, withBase } from './base';
import { browser } from './hub';
import { Link, navigate, usePath } from './router';
import { PolderApp } from './shell/PolderApp';
import { mockApi, serveUnder, TEST_SESSION } from './testing';

const NEXT = { body: { redirect: 'https://app.example.com/authorize?client_id=prd_1' } };
const routes = [
  { path: '/', render: () => <h1>Alerts</h1> },
  { path: '/schedules', render: () => <h1>Schedules</h1> },
  { path: '/schedules/:id', render: ({ id }: Record<string, string>) => <h1>Schedule {id}</h1> },
];
const nav = [{ label: 'Schedules', icon: 'timeline' as const, href: '/schedules' }];
const show = () => render(<PolderApp product="oncall" productName="On-call" nav={nav} routes={routes} />);
const go = vi.fn();

beforeEach(() => {
  go.mockReset();
  browser.go = go;
});

describe('the address of the server', () => {
  afterEach(() => document.head.querySelector('meta[name="polder-server"]')?.remove());

  const tell = (content: string) => {
    const meta = document.createElement('meta');
    meta.name = 'polder-server';
    meta.content = content;
    document.head.append(meta);
  };

  it('is where the screens came from', () => {
    expect(serverOrigin()).toBe(window.location.origin);
    expect(serverUrl('/schedules')).toBe(`${window.location.origin}/schedules`);
  });

  it('can be told to screens that are not served by the server', () => {
    tell('https://polder.example.com/');
    expect(serverUrl('/schedules')).toBe('https://polder.example.com/schedules');
  });
});

describe.each(['', '/on-call'])('an app served under "%s"', (base) => {
  const signedIn = () =>
    mockApi({
      [`GET ${base}/v1/session`]: {
        body: {
          ...TEST_SESSION,
          products: [
            { key: 'on-call', name: 'On-call', description: 'Alerts', url: null },
            { key: 'work', name: 'Work', description: 'Items', url: 'https://app.example.com/work' },
          ],
        },
      },
      [`DELETE ${base}/v1/session`]: { status: 204 },
    });

  it('calls the API under the path, also for the next page of a list', async () => {
    serveUnder(base);
    const calls = mockApi({
      [`GET ${base}/v1/people`]: { body: { items: [1], next_cursor: 'a' } },
      [`GET ${base}/v1/people?cursor=a`]: { body: { items: [2], next_cursor: null } },
    });
    expect(await api.all('/v1/people')).toEqual([1, 2]);
    expect(calls.map((call) => call.path)).toEqual([`${base}/v1/people`, `${base}/v1/people?cursor=a`]);
  });

  it('opens a deep link, keeps the path in links and follows the back button', async () => {
    const user = userEvent.setup();
    serveUnder(base, '/schedules/sch_1');
    signedIn();
    show();
    await screen.findByRole('heading', { name: 'Schedule sch_1' });

    const link = screen.getByRole('link', { name: 'Schedules' });
    expect(link.getAttribute('href')).toBe(`${base}/schedules`);
    expect(link.getAttribute('aria-current')).toBe('page');
    await user.click(link);
    await screen.findByRole('heading', { name: 'Schedules' });
    expect(window.location.pathname).toBe(`${base}/schedules`);

    act(() => window.history.back());
    await screen.findByRole('heading', { name: 'Schedule sch_1' });
    expect(window.location.pathname).toBe(`${base}/schedules/sch_1`);
  });

  it('shows the start page and goes there after signing out', async () => {
    const user = userEvent.setup();
    serveUnder(base);
    signedIn();
    show();
    await screen.findByRole('heading', { name: 'Alerts' });
    expect(screen.getByRole('link', { name: 'Settings' }).getAttribute('href')).toBe(`${base}/api-tokens`);
    await user.click(screen.getByRole('button', { name: 'Your account, Noor Bakker' }));
    await user.click(screen.getByRole('button', { name: 'Sign out' }));
    await screen.findByRole('heading', { name: 'Sign in to Polder On-call' });
    expect(window.location.pathname).toBe(`${base}/`);
  });

  it('links to another product by its full address', async () => {
    const user = userEvent.setup();
    serveUnder(base);
    signedIn();
    show();
    await screen.findByRole('heading', { name: 'Alerts' });
    await user.click(screen.getByRole('button', { name: /switch product/ }));
    expect(screen.getByRole('menuitem', { name: 'Work' }).getAttribute('href')).toBe('https://app.example.com/work');
    expect(screen.getByRole('menuitem', { name: 'On-call' }).getAttribute('href')).toBe(`${base}/`);
  });

  it('asks to come back to the app path, without the path of the product', async () => {
    serveUnder(base, '/schedules/sch_1?from=mail');
    const calls = mockApi({
      [`GET ${base}/v1/session`]: { status: 401 },
      [`POST ${base}/v1/hub/sign-in`]: NEXT,
    });
    show();
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
    expect(calls.at(-1)!.body).toEqual({ return_to: '/schedules/sch_1?from=mail' });
  });

  it('comes back from Hub to the page under the path', async () => {
    serveUnder(base, '/signed-in?state=s&code=c');
    mockApi({
      [`GET ${base}/v1/session`]: { status: 401 },
      [`POST ${base}/v1/hub/finish`]: { body: { session: TEST_SESSION, return_to: '/schedules/sch_1?from=mail' } },
    });
    show();
    await screen.findByRole('heading', { name: 'Schedule sch_1' });
    expect(window.location.pathname + window.location.search).toBe(`${base}/schedules/sch_1?from=mail`);
  });
});

function Where() {
  return <p>at {usePath()}</p>;
}

describe('the path of a product', () => {
  it('is empty without the tag of the server', () => {
    expect(basePath()).toBe('');
    expect(withBase('/alerts')).toBe('/alerts');
  });

  it('is not there for a path that only starts with the same letters', () => {
    serveUnder('/on-call');
    expect(appPath('/on-call')).toBe('/');
    expect(appPath('/on-call?new')).toBe('/?new');
    expect(appPath('/on-call/alerts/1#x')).toBe('/alerts/1#x');
    expect(appPath('/on-callx')).toBeNull();
    expect(appPath('/on-callx/alerts')).toBeNull();
    expect(appPath('/work/items/A-1')).toBeNull();
  });

  it('opens with or without a slash at the end', () => {
    serveUnder('/on-call');
    window.history.replaceState(null, '', '/on-call');
    render(<Where />);
    screen.getByText('at /');
  });

  it('leaves the other products to the server when this app is Hub, at the root', () => {
    for (const product of ['on-call', 'catalog', 'work', 'docs']) {
      expect(isAppLink(`/${product}`)).toBe(false);
      expect(isAppLink(`/${product}/#sign-in`)).toBe(false);
    }
    expect(isAppLink('/people')).toBe(true);
    expect(isAppLink('/organisations')).toBe(true);
    expect(isAppLink('//evil.example/')).toBe(false);

    const assign = vi.fn();
    vi.stubGlobal('location', { pathname: '/', assign });
    navigate('/work/items/A-1');
    expect(assign).toHaveBeenCalledWith('/work/items/A-1');
  });

  it('does not take over a click on a link to another product', async () => {
    const user = userEvent.setup();
    let stopped: boolean | undefined;
    const watch = (event: Event) => {
      stopped = event.defaultPrevented;
      // jsdom cannot load another page.
      event.preventDefault();
    };
    window.addEventListener('click', watch);
    render(<Link href="/docs/pages/pag_1">Runbook</Link>);
    await user.click(screen.getByRole('link'));
    window.removeEventListener('click', watch);
    expect(stopped).toBe(false);
    expect(window.location.pathname).toBe('/');
  });
});
