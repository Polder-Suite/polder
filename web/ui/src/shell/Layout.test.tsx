import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { mockApi, TEST_SESSION } from '../testing';
import type { NavItem } from './Layout';
import { MenuSection } from './Menu';
import { PolderApp } from './PolderApp';

const nav: NavItem[] = [{ label: 'Alerts', icon: 'alert', href: '/', also: ['/alerts'] }];
const settings: NavItem[] = [
  { label: 'Escalation', icon: 'list', href: '/policies', permission: 'policies:read' },
  { label: 'Teams', icon: 'people', href: '/teams', permission: 'people:read' },
];
const routes = [
  { path: '/', render: () => <h1>Alerts</h1> },
  { path: '/policies', render: () => <h1>Escalation</h1> },
  { path: '/teams', render: () => <h1>Teams</h1> },
];
const Live = () => (
  <MenuSection title="On call now">
    <a href="#someone">Noor</a>
  </MenuSection>
);

function show(address: string, permissions: string[], product: 'oncall' | 'hub' = 'oncall') {
  window.history.replaceState(null, '', address);
  mockApi({ 'GET /v1/session': { body: { ...TEST_SESSION, permissions } } });
  render(
    <PolderApp
      product={product}
      productName="On-call"
      nav={nav}
      menu={Live}
      settings={product === 'hub' ? [] : settings}
      routes={routes}
    />,
  );
}
const menu = () => screen.getByRole('navigation', { name: 'On-call' });
const links = () => within(menu()).getAllByRole('link').map((link) => link.textContent);
const ALL = ['policies:read', 'people:read', 'accounts:write'];

describe('the menu', () => {
  it('has the pages, what is live and Settings, which is a menu of its own', async () => {
    const user = userEvent.setup();
    show('/', ALL);
    await screen.findByRole('heading', { name: 'Alerts' });
    expect(links()).toEqual(['Alerts', 'Noor', 'Settings']);
    within(menu()).getByRole('region', { name: 'On call now' });

    await user.click(within(menu()).getByRole('link', { name: 'Settings' }));
    await screen.findByRole('heading', { name: 'Escalation' });
    expect(links()).toEqual(['Back to On-call', 'Escalation', 'Teams', 'API tokens', 'People in Polder Hub']);
    expect(within(menu()).getByRole('link', { name: 'Escalation' }).getAttribute('aria-current')).toBe('page');

    await user.click(within(menu()).getByRole('link', { name: 'Back to On-call' }));
    await screen.findByRole('heading', { name: 'Alerts' });
    expect(links()).toEqual(['Alerts', 'Noor', 'Settings']);
  });

  it('says at the old addresses that people are managed in Hub', async () => {
    for (const address of ['/people', '/sign-in-settings']) {
      show(address, ['people:read']);
      await screen.findByText(/People are managed in Polder Hub/);
      expect(links()[0]).toBe('Back to On-call');
      screen.getByText('Ask an admin of your organisation to change something.');
      cleanup();
    }
  });

  it('only offers the settings that the person may see', async () => {
    const user = userEvent.setup();
    show('/', ['people:read']);
    await user.click(await screen.findByRole('link', { name: 'Settings' }));
    await screen.findByRole('heading', { name: 'Teams' });
    expect(links()).toEqual(['Back to On-call', 'Teams', 'API tokens']);
  });

  it('has no Settings link without settings pages', async () => {
    show('/', ALL, 'hub');
    await screen.findByRole('heading', { name: 'Alerts' });
    expect(screen.queryByRole('link', { name: 'Settings' })).toBeNull();
  });

  it('leaves the settings pages out of the menu of the person', async () => {
    const user = userEvent.setup();
    show('/', ALL);
    await user.click(await screen.findByRole('button', { name: 'Your account, Noor Bakker' }));
    screen.getByRole('button', { name: 'Sign out' });
    expect(screen.queryByRole('link', { name: /API tokens|People in/ })).toBeNull();
  });

  it('closes on a narrow screen after choosing, also something on the same page', async () => {
    const user = userEvent.setup();
    show('/', ALL);
    const button = await screen.findByRole('button', { name: 'Menu' });
    await user.click(button);
    expect(button.getAttribute('aria-expanded')).toBe('true');
    await user.click(screen.getByRole('link', { name: 'Noor' }));
    await waitFor(() => expect(button.getAttribute('aria-expanded')).toBe('false'));
  });
});
