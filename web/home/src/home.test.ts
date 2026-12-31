import { screen, within } from '@testing-library/dom';
import { beforeEach, expect, test } from 'vitest';
import page from '../index.html?raw';
import { isNewPush, nextStop } from './glide';
import { monthlyPrice, showGitHubLinks, startPrice } from './page';

beforeEach(() => {
  document.body.innerHTML = new DOMParser().parseFromString(page, 'text/html').body.innerHTML;
});

test('every link on the page goes to a part that exists', () => {
  const links = [...document.querySelectorAll('a[href^="#"]')];
  expect(links.length).toBeGreaterThan(0);
  for (const link of links) {
    expect(document.querySelector(link.getAttribute('href') ?? ''), link.outerHTML).not.toBeNull();
  }
});

test('GitHub links stay hidden without an address', () => {
  showGitHubLinks('');
  expect(screen.queryByRole('link', { name: /GitHub/ })).toBeNull();
  expect(screen.getAllByRole('link', { name: 'See the prices' }).length).toBe(2);
});

test('GitHub links appear with an address', () => {
  showGitHubLinks('https://git.example/polder');
  const links = screen.getAllByRole('link', { name: /GitHub/ });
  expect(links.map((link) => link.getAttribute('href'))).toEqual(Array(3).fill('https://git.example/polder'));
  expect(screen.getAllByRole('link', { name: 'See the prices' }).length).toBe(1);
});

test('the products at the top are links to their own part of the page', () => {
  const products = within(screen.getByRole('navigation', { name: 'Products' })).getAllByRole('link');
  expect(products.map((link) => link.querySelector('b')?.textContent)).toEqual(['On-call', 'Catalog', 'Chat', 'Work', 'Docs']);
  for (const link of products) {
    expect(document.querySelector(`article${link.getAttribute('href')}`), link.outerHTML).not.toBeNull();
  }
});

test('hosting has a minimum price', () => {
  expect(monthlyPrice(1)).toBe(10);
  expect(monthlyPrice(5)).toBe(10);
  expect(monthlyPrice(40)).toBe(80);
});

test('the slider shows the price', () => {
  startPrice();
  const slider = screen.getByRole<HTMLInputElement>('slider', { name: 'How many people?' });
  slider.value = '100';
  slider.dispatchEvent(new Event('input'));
  expect(screen.getByText('100 people: €200 a month')).toBeTruthy();
});

test('one scroll goes to the next or the previous stop', () => {
  const stops = [0, 700, 1800, 2900];
  expect(nextStop(stops, 0, 1)).toBe(700);
  expect(nextStop(stops, 900, 1)).toBe(1800);
  expect(nextStop(stops, 1800, -1)).toBe(700);
  expect(nextStop(stops, 1799.6, 1)).toBe(2900);
});

test('scrolling is free above the first stop and past the last one', () => {
  const stops = [0, 700, 1800];
  expect(nextStop(stops, 0, -1)).toBeUndefined();
  expect(nextStop(stops, 1800, 1)).toBeUndefined();
  expect(nextStop(stops, 2400, -1)).toBeUndefined();
});

test('a touchpad that rolls on is not a new push', () => {
  expect(isNewPush({ gap: 16, size: 40, previous: 48 })).toBe(false);
  expect(isNewPush({ gap: 16, size: 4, previous: 4 })).toBe(false);
  expect(isNewPush({ gap: 300, size: 4, previous: 4 })).toBe(true);
  // A mouse wheel that keeps turning sends the same size every time.
  expect(isNewPush({ gap: 60, size: 100, previous: 100 })).toBe(true);
});
