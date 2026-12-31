import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { InstalledProduct } from '../products';
import { TEST_SESSION, WithSession } from '../testing';
import { ProductMenu } from './ProductMenu';

const onCall = { key: 'on-call', name: 'On-call', description: 'Alerts', url: null };
const catalog = { key: 'catalog', name: 'Catalog', description: 'Services', url: 'https://catalog.example' };
const work = { key: 'work', name: 'Work', description: 'Tasks', url: 'http://127.0.0.1:4102' };

const show = (...products: InstalledProduct[]) =>
  render(
    <WithSession session={{ ...TEST_SESSION, products }}>
      <ProductMenu product="oncall" productName="On-call" />
      <button type="button">Elsewhere</button>
    </WithSession>,
  );
const button = () => screen.getByRole('button', { name: /^On-call\s?, switch product$/ });
const item = (name: string) => screen.getByRole('menuitem', { name });
const focused = () => document.activeElement;

describe('Product menu', () => {
  it('shows what comes later, also when there are no other products', async () => {
    const user = userEvent.setup();
    show(onCall);
    await user.click(button());
    const later = within(screen.getByRole('group', { name: 'Coming later' }));
    later.getByRole('menuitem', { name: 'Docs', description: 'Pages and runbooks' });
    later.getByRole('menuitem', { name: 'Chat', description: 'Team rooms, and a room for every incident' });
    for (const planned of later.getAllByRole('menuitem')) {
      expect(planned.getAttribute('aria-disabled')).toBe('true');
      expect(planned.closest('a, [href], [tabindex]')).toBeNull();
    }
    expect(screen.queryByRole('menuitem', { name: 'Work' })).toBeNull();
    screen.getByRole('menu', { description: /Coming later.*Docs.*Chat/ });

    await user.keyboard('{ArrowDown}');
    expect(focused()).toBe(item('On-call'));
    await user.click(item('Docs'));
    screen.getByRole('menu');
  });

  it('shows a product with an address only as a link', async () => {
    show(onCall, { key: 'docs', name: 'Docs', description: 'Pages', url: 'https://docs.example' });
    await userEvent.click(button());
    expect(item('Docs').getAttribute('href')).toBe('https://docs.example');
    expect(within(screen.getByRole('group', { name: 'Coming later' })).getAllByRole('menuitem')).toHaveLength(1);
  });

  it('links to the other products and marks this one', async () => {
    show(onCall, catalog, work);
    expect(button().getAttribute('aria-expanded')).toBe('false');
    await userEvent.click(button());
    expect(button().getAttribute('aria-expanded')).toBe('true');
    screen.getByRole('menu', { name: 'Products' });
    const links = screen.getAllByRole('menuitem').filter((link) => link.matches('a'));
    expect(links.map((link) => link.getAttribute('href'))).toEqual([
      '/',
      'https://catalog.example',
      'http://127.0.0.1:4102',
    ]);
    expect(item('On-call').getAttribute('aria-current')).toBe('true');
    expect(item('Catalog').getAttribute('aria-current')).toBeNull();
    expect(item('Catalog').getAttribute('target')).toBeNull();
    screen.getByRole('menuitem', { name: 'Catalog', description: 'Services' });
  });

  it.each(['{Enter}', ' ', '{ArrowDown}'])('opens with the key "%s"', async (key) => {
    const user = userEvent.setup();
    show(onCall, catalog);
    button().focus();
    await user.keyboard(key);
    expect(focused()).toBe(item('On-call'));
  });

  it('moves with the arrows, and follows a link with the space bar', async () => {
    const user = userEvent.setup();
    show(onCall, catalog, work);
    await user.click(button());
    await user.keyboard('{ArrowDown}');
    expect(focused()).toBe(item('Catalog'));
    await user.keyboard('{End}{ArrowDown}');
    expect(focused()).toBe(item('On-call'));
    await user.keyboard('{ArrowUp}');
    expect(focused()).toBe(item('Work'));
    await user.keyboard('{Home}');
    expect(focused()).toBe(item('On-call'));

    window.history.replaceState(null, '', '/schedules');
    await user.keyboard(' ');
    expect(window.location.pathname).toBe('/');
    expect(screen.queryByRole('menu')).toBeNull();
    expect(focused()).toBe(button());
  });

  it('closes on Escape, Tab and a click outside', async () => {
    const user = userEvent.setup();
    show(onCall, catalog);
    await user.click(button());
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('menu')).toBeNull();
    expect(focused()).toBe(button());

    await user.keyboard('{Enter}{Tab}');
    expect(screen.queryByRole('menu')).toBeNull();
    expect(focused()).toBe(screen.getByRole('button', { name: 'Elsewhere' }));

    await user.click(button());
    await user.click(document.body);
    expect(screen.queryByRole('menu')).toBeNull();
  });
});
