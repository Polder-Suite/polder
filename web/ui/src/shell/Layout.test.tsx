import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { mockApi, TEST_SESSION } from '../testing';
import type { NavItem } from './Layout';
import { MenuSection } from './Menu';
import { PolderApp } from './PolderApp';

const nav: NavItem[] = [{ label: 'Alerts', icon: 'alert', href: '/', also: ['/alerts'] }];
const settings: NavItem[] = [
  { label: 'Escalation', icon: 'list', href: '/policies', permission: 'policies:read' },
  { label: 'People', icon: 'people', href: '/people', permission: 'people:read' },
];
const routes = [
  { path: '/', render: () => <h1>Alerts</h1> },
  { path: '/policies', render: () => <h1>Escalation</h1> },
  { path: '/people', render: () => <h1>People</h1> },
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
    expect(links()).toEqual(['Back to On-call', 'Escalation', 'People', 'API tokens', 'Sign-in settings']);
    expect(within(menu()).getByRole('link', { name: 'Escalation' }).getAttribute('aria-current')).toBe('page');

    await user.click(within(menu()).getByRole('link', { name: 'Back to On-call' }));
    await screen.findByRole('heading', { name: 'Alerts' });
    expect(links()).toEqual(['Alerts', 'Noor', 'Settings']);
  });

  it('shows the settings menu at an old address', async () => {
    show('/people', ALL);
    await screen.findByRole('heading', { name: 'People' });
    expect(links()[0]).toBe('Back to On-call');
  });

  it('only offers the settings that the person may see', async () => {
    const user = userEvent.setup();
    show('/', ['people:read']);
    await user.click(await screen.findByRole('link', { name: 'Settings' }));
    await screen.findByRole('heading', { name: 'People' });
    expect(links()).toEqual(['Back to On-call', 'People', 'API tokens']);
  });

  it('has no Settings link without settings pages', async () => {
    show('/', ALL, 'hub');
    await screen.findByRole('heading', { name: 'Alerts' });
    expect(screen.queryByRole('link', { name: 'Settings' })).toBeNull();
  });

  it('leaves tokens and sign-in settings out of the menu of the person', async () => {
    const user = userEvent.setup();
    show('/', ALL);
    await user.click(await screen.findByRole('button', { name: 'Your account, Noor Bakker' }));
    screen.getByRole('button', { name: 'Sign out' });
    expect(screen.queryByRole('link', { name: /API tokens|Sign-in settings/ })).toBeNull();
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
