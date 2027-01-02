import { screen, within } from '@testing-library/dom';
import { beforeEach, expect, test, vi } from 'vitest';
import page from '../index.html?raw';
import { isNewPush, nextStop } from './glide';
import { startBar, startLinks } from './navigation';
import { showGitHubLinks, showHubLinks, showRailwayLink } from './page';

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
  expect(screen.queryByRole('link', { name: 'GitHub' })).toBeNull();
  expect(screen.queryByRole('link', { name: 'Install with Docker' })).toBeNull();
});

test('GitHub links appear with an address, and the ways to install go to their own part', () => {
  showGitHubLinks('https://git.example/polder');
  const address = (name: string) => screen.getAllByRole('link', { name }).map((link) => link.getAttribute('href'));
  expect(address('GitHub')).toEqual(Array(2).fill('https://git.example/polder'));
  expect(address('Install with Docker')).toEqual(['https://git.example/polder#run-everything-in-one-container']);
  expect(address('Install on Kubernetes')).toEqual(['https://git.example/polder/tree/main/charts/polder-suite#readme']);
});

test('the header, the bar and the top of the page all lead to getting started', () => {
  for (const place of ['.nav', '#bar', '.hero']) {
    const link = within(document.querySelector<HTMLElement>(place)!).getByText('Get started');
    expect(link.getAttribute('href'), place).toBe('#get-started');
  }
});

test('the Railway button shows only with a template', () => {
  showRailwayLink('');
  expect(screen.queryByRole('link', { name: 'Deploy on Railway' })).toBeNull();
  showRailwayLink('https://railway.example/new/template/abc');
  const button = screen.getByRole('link', { name: 'Deploy on Railway' });
  expect(button.getAttribute('href')).toBe('https://railway.example/new/template/abc');
});

test('sign-up stays hidden without a Hub', () => {
  showHubLinks('');
  expect(screen.queryByRole('link', { name: /Sign up/ })).toBeNull();
  expect(screen.queryByRole('link', { name: 'Sign in' })).toBeNull();
});

test('sign-up and sign-in go to the Hub', () => {
  showHubLinks('https://hub.example/');
  expect(screen.getByRole('link', { name: 'Sign up for the free beta' }).getAttribute('href')).toBe('https://hub.example/sign-up');
  expect(screen.getByRole('link', { name: 'Sign in' }).getAttribute('href')).toBe('https://hub.example/sign-in');
});

test('the products at the top are links to their own part of the page', () => {
  const products = within(screen.getByRole('navigation', { name: 'Products' })).getAllByRole('link');
  expect(products.map((link) => link.querySelector('b')?.textContent)).toEqual(['On-call', 'Catalog', 'Chat', 'Work', 'Docs']);
  for (const link of products) {
    expect(document.querySelector(`article${link.getAttribute('href')}`), link.outerHTML).not.toBeNull();
  }
});

test('the page says it is a free beta, without a price', () => {
  expect(screen.getByRole('link', { name: 'Polder Suite, free beta' })).toBeTruthy();
  expect(document.body.textContent).not.toContain('€');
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

/** Puts the parts of the page below each other, 1000 pixels apart, with the given one at the top of the screen. */
function scrollToPart(id: string) {
  const parts = [...document.querySelectorAll('.hero, .pr article, main > section:not(.hero, .pr)')];
  const current = parts.findIndex((part) => part.id === id);
  parts.forEach((part, index) => {
    part.getBoundingClientRect = () => new DOMRect(0, (index - current) * 1000, 1000, 1000);
  });
  window.dispatchEvent(new Event('scroll'));
}

test('the bar shows where you are, and hides at the top', async () => {
  startBar();
  const bar = document.getElementById('bar');
  const current = () => bar?.querySelector('[aria-current]')?.textContent?.trim();
  scrollToPart('');
  await vi.waitFor(() => expect(bar?.hasAttribute('inert')).toBe(true));
  scrollToPart('chat');
  await vi.waitFor(() => expect(current()).toBe('Chat'));
  expect(bar?.hasAttribute('inert')).toBe(false);
  scrollToPart('oncall');
  await vi.waitFor(() => expect(current()).toBe('On-call'));
  scrollToPart('get-started');
  await vi.waitFor(() => expect(current()).toBe('Get started'));
  scrollToPart('connect');
  await vi.waitFor(() => expect(current()).toBeUndefined());
});

test('a link jumps to its part, and does nothing when you are already there', () => {
  const scrollTo = vi.fn();
  vi.stubGlobal('scrollTo', scrollTo);
  startLinks();
  const chat = within(screen.getByRole('navigation', { name: 'Products' })).getByRole('link', { name: /Chat/ });
  const chatPart = document.getElementById('chat')!;
  chatPart.getBoundingClientRect = () => new DOMRect(0, 1000, 1000, 1000);
  chat.click();
  expect(scrollTo).toHaveBeenCalledOnce();
  expect(window.location.hash).toBe('#chat');
  expect(document.activeElement?.id).toBe('chat');
  chatPart.getBoundingClientRect = () => new DOMRect(0, 0, 1000, 1000);
  chat.click();
  expect(scrollTo).toHaveBeenCalledOnce();
});

test('the fields at the bottom, which come in wider than the screen, are clipped', () => {
  expect(document.querySelector('.fields > .land')).not.toBeNull();
});
