import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { PolderApp } from '@polder/ui';
import { type Reply } from '@polder/ui/testing';
import { WorkMenu } from './Menu';
import { nav, routes, settings } from './routes';
import { list, mockWork, PAY, SESSION, writes } from './testing';

const PROJECTS = 'GET /v1/projects?limit=200';
const WEB = { ...PAY, key: 'WEB', name: 'Web' };

function show(address: string, others: Record<string, Reply | (() => Reply)> = {}) {
  window.history.replaceState(null, '', address);
  const calls = mockWork({ 'GET /v1/session': { body: SESSION }, ...others });
  render(<PolderApp product="work" productName="Work" nav={nav} menu={WorkMenu} settings={settings} routes={routes} />);
  return calls;
}
const projects = () => screen.findByRole('region', { name: 'Projects' });

describe('the menu of Work', () => {
  it('lists the projects, with the pages of the current one under its name', async () => {
    const calls = show('/backlog?project=WEB', { [PROJECTS]: list(PAY, WEB) });
    const pages = await within(await projects()).findByRole('list', { name: 'Pages of Web' });
    expect(within(pages).getAllByRole('link').map((link) => link.getAttribute('href'))).toEqual([
      '/?project=WEB',
      '/backlog?project=WEB',
      '/cycles?project=WEB',
    ]);
    expect(within(pages).getByRole('link', { name: 'Backlog' }).getAttribute('aria-current')).toBe('page');
    expect(screen.getByRole('link', { name: 'Web' }).getAttribute('aria-current')).toBe('true');
    // Choosing another project keeps the view.
    expect(screen.getByRole('link', { name: 'Payments' }).getAttribute('href')).toBe('/backlog?project=PAY');
    expect(calls.filter((call) => `GET ${call.path}` === PROJECTS)).toHaveLength(1);
  });

  it('shows a new project at once', async () => {
    const user = userEvent.setup();
    let made = false;
    const calls = show('/', {
      [PROJECTS]: () => (made ? list(PAY, WEB) : list(PAY)),
      'PUT /v1/projects/WEB': () => {
        made = true;
        return { body: WEB };
      },
    });
    await user.click(within(await projects()).getByRole('button', { name: 'New project' }));
    await user.type(screen.getByLabelText('Name'), 'Web');
    await user.click(screen.getByRole('button', { name: 'Make project' }));
    await screen.findByRole('list', { name: 'Pages of Web' });
    expect(window.location.search).toBe('?project=WEB');
    expect(writes(calls)).toHaveLength(1);
  });

  it('keeps a long list short', async () => {
    const user = userEvent.setup();
    const many = Array.from({ length: 12 }, (_, at) => ({ ...PAY, key: `P${at}`, name: `Project ${at}` }));
    show('/people?', { [PROJECTS]: list(...many) });
    await user.click(await screen.findByRole('link', { name: 'Back to Work' }));
    const menu = await projects();
    await user.click(within(menu).getByRole('button', { name: 'Show all 12' }));
    within(menu).getByRole('link', { name: 'Project 11' });
  });

  it('leaves the page working when the projects cannot load', async () => {
    show('/people', { [PROJECTS]: { status: 500 } });
    await screen.findByRole('heading', { name: 'People' });
    await userEvent.click(screen.getByRole('link', { name: 'Back to Work' }));
    await screen.findByRole('alert');
    expect(screen.queryByRole('region', { name: 'Projects' })).toBeNull();
    screen.getByRole('link', { name: 'Settings' });
  });
});
